"""The app's real window, maximized, on a Windows desktop apart: nothing shows on the player's screen.

    python tools/window_check.py out.png

SHOTS=9,11 saves the window as Windows shows it, that many seconds after it comes, in out-9.png: a mock-up's page is in
those, and not in the app's own picture. Takes the environment of probe.py, and RESTORE=s to restore the window s seconds after it shows; says the window's place, and whether Windows draws it a title bar.
"""
import ctypes, os, pathlib, sys, time
from ctypes import wintypes as w
user, kernel = ctypes.WinDLL('user32', use_last_error=True), ctypes.WinDLL('kernel32', use_last_error=True)
dwm = ctypes.WinDLL('dwmapi')
user.CreateDesktopW.restype = w.HANDLE
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID]
user.GetPropW.restype = w.HANDLE

class Startup(ctypes.Structure):
    _fields_ = [('cb', w.DWORD), ('r1', w.LPWSTR), ('desktop', w.LPWSTR), ('title', w.LPWSTR)] + [(f'n{i}', w.DWORD) for i in range(8)] + [('show', w.WORD), ('r2', w.WORD), ('r3', w.LPVOID), ('i', w.HANDLE), ('o', w.HANDLE), ('e', w.HANDLE)]
class Process(ctypes.Structure):
    _fields_ = [('process', w.HANDLE), ('thread', w.HANDLE), ('pid', w.DWORD), ('tid', w.DWORD)]

name = f'atelier-check-{os.getpid()}'
desktop = user.CreateDesktopW(name, None, None, 0, 0x10000000, None)
if not desktop:
    sys.exit(f'no desktop apart: {ctypes.get_last_error()}')
user.SetThreadDesktop(w.HANDLE(desktop))
os.environ['ATELIER_PROBE_MAXIMIZED'] = '1'
startup, process = Startup(desktop=name), Process()
startup.cb = ctypes.sizeof(startup)
probe = pathlib.Path(__file__).with_name('probe.py')
line = ctypes.create_unicode_buffer(f'"{sys.executable}" "{probe}" "{sys.argv[1]}"')
if not kernel.CreateProcessW(None, line, None, None, False, 0x08000000, None, None, ctypes.byref(startup), ctypes.byref(process)):
    sys.exit(f'not started: {ctypes.get_last_error()}')
seen = handle = None
restore = float(os.environ.get('RESTORE', 0))
@ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
def look(window, _):
    global seen, handle
    text = ctypes.create_unicode_buffer(200)
    user.GetWindowTextW(window, text, 200)
    if 'Ai-telier' in text.value and user.IsWindowVisible(window):
        outer, inner, corner = w.RECT(), w.RECT(), w.POINT(0, 0)
        user.GetWindowRect(window, ctypes.byref(outer)); user.GetClientRect(window, ctypes.byref(inner)); user.ClientToScreen(window, ctypes.byref(corner))
        seen = dict(maximized=bool(user.IsZoomed(window)), window=(outer.left, outer.top, outer.right, outer.bottom),
                    drawn=(corner.x, corner.y, corner.x + inner.right, corner.y + inner.bottom))
        cloaked = w.DWORD(); dwm.DwmGetWindowAttribute(w.HWND(window), 14, ctypes.byref(cloaked), 4)
        seen['veiled'] = bool(cloaked.value & 1)
        handle = window
        seen['not_a_game'] = bool(user.GetPropW(w.HWND(window), 'NonRudeHWND'))
        seen['title_bar'] = seen['drawn'][1] - max(seen['window'][1], 0) > 4
    return True
def shoot(window, name):
    from PIL import Image
    gdi = ctypes.WinDLL('gdi32')
    for call in (user.GetDC, gdi.CreateCompatibleDC, gdi.CreateCompatibleBitmap): call.restype = w.HANDLE
    area = w.RECT(); user.GetWindowRect(w.HWND(window), ctypes.byref(area))
    wide, high = area.right - area.left, area.bottom - area.top
    screen = w.HANDLE(user.GetDC(None)); memory = w.HANDLE(gdi.CreateCompatibleDC(screen)); picture = w.HANDLE(gdi.CreateCompatibleBitmap(screen, wide, high))
    gdi.SelectObject(memory, picture)
    drawn = user.PrintWindow(w.HWND(window), memory, 2)
    about = (ctypes.c_uint32 * 10)(40, wide, (-high) & 0xffffffff, 1 | 32 << 16)
    bits = ctypes.create_string_buffer(wide * high * 4)
    gdi.GetDIBits(memory, picture, 0, high, bits, about, 0)
    Image.frombuffer('RGB', (wide, high), bits, 'raw', 'BGRX', 0, 1).save(name)
    gdi.DeleteObject(picture); gdi.DeleteDC(memory); user.ReleaseDC(None, screen)
    print('shot', name, bool(drawn), flush=True)
shots = sorted(float(s) for s in os.environ.get('SHOTS', '').split(',') if s)
until = time.time() + 60
last = first = None
while kernel.WaitForSingleObject(w.HANDLE(process.process), 3) and time.time() < until:
    user.EnumDesktopWindows(w.HANDLE(desktop), look, 0)
    if seen != last:
        last = seen
        first = first or time.time()
        print(f'{time.time() - first:.3f}', seen, flush=True)
    if shots and first and time.time() - first > shots[0]:
        shoot(handle, sys.argv[1].replace('.png', f'-{shots.pop(0):g}.png'))
    if restore and first and time.time() - first > restore:
        restore = 0
        print('restored', flush=True)
        user.ShowWindowAsync(w.HWND(handle), 9)
area = w.RECT(); user.SystemParametersInfoW(0x30, 0, ctypes.byref(area), 0)
print('work area', (area.left, area.top, area.right, area.bottom))
user.CloseDesktop(w.HANDLE(desktop))
