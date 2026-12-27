//! A web page inside the window: a mock-up a session made, drawn by WebView2, the engine
//! of Microsoft Edge that Windows 11 has. It is a window of its own laid over ours, so
//! nothing of ours can be drawn over it: see `ui/mockup.rs` for what hides it.
//!
//! An agent wrote the page: it reads the files beside it that a page is made of, and the
//! usual libraries, and nothing else. No account, no memory, no download, no camera.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{NewWindowResponse, PermissionResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

const HOME: &str = "https://maquette.localhost/";
/// What a page may read beside it, and how it is named to the browser.
const KINDS: [(&str, &str); 15] = [
    ("html", "text/html; charset=utf-8"), ("htm", "text/html; charset=utf-8"), ("css", "text/css; charset=utf-8"), ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"), ("svg", "image/svg+xml"), ("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"),
    ("gif", "image/gif"), ("webp", "image/webp"), ("woff", "font/woff"), ("woff2", "font/woff2"), ("mp3", "audio/mpeg"), ("wav", "audio/wav"),
];
/// Where pages take their libraries and letters from. Anywhere else, a page could send
/// there what it has read.
const RULES: &str = "default-src 'self' data: blob:; \
    script-src 'self' 'unsafe-inline' 'unsafe-eval' blob: https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
    style-src 'self' 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com https://fonts.googleapis.com; \
    font-src 'self' data: https://fonts.gstatic.com https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
    form-action 'none'; base-uri 'self'";

/// Whether a file is a page to show: on a disk of this PC, never another machine's.
pub fn is_page(path: &Path) -> bool {
    let here = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)));
    let kind = path.extension().map(|kind| kind.to_string_lossy().to_lowercase()).unwrap_or_default();
    here && matches!(kind.as_str(), "html" | "htm") && path.is_file()
}

/// `%C3%A9` and the like, back as letters.
fn unescaped(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let two = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&two).ok()?, 16).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

fn escaped(name: &str) -> String {
    name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A file the page asks for: only one of those kinds, in the page's folder or under it.
fn served(folder: &Path, asked: &str) -> Option<(Vec<u8>, &'static str)> {
    let asked = PathBuf::from(unescaped(asked.trim_start_matches('/'))?);
    if !asked.components().all(|part| matches!(part, Component::Normal(_))) {
        return None;
    }
    let kind = asked.extension()?.to_string_lossy().to_lowercase();
    let kind = KINDS.iter().find(|(name, _)| *name == kind)?.1;
    // A link in the folder could lead out of it.
    let (folder, path) = (folder.canonicalize().ok()?, folder.join(asked).canonicalize().ok()?);
    if !path.starts_with(&folder) {
        return None;
    }
    Some((std::fs::read(path).ok()?, kind))
}

/// Where a page is, in the window's own pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Place {
    fn bounds(self) -> wry::Rect {
        wry::Rect { position: PhysicalPosition::new(self.x, self.y).into(), size: PhysicalSize::new(self.width.max(1), self.height.max(1)).into() }
    }
}

pub struct Page {
    view: WebView,
    // Its folder is read from there as long as the page lives.
    _context: WebContext,
    file: PathBuf,
    place: Place,
    corner: i32,
    seen: bool,
    /// A site the page wants to go to: the player says whether.
    pub wants: Arc<Mutex<Option<String>>>,
}

impl Page {
    /// Opens it unseen: `show` once it is where it should be. `data` is where the engine keeps its files.
    pub fn open(window: &impl HasWindowHandle, data: &Path, file: &Path, place: Place, dark: bool, wake: impl Fn() + Clone + 'static) -> Result<Page, String> {
        let folder = file.parent().ok_or("pas de dossier")?.to_path_buf();
        let wants: Arc<Mutex<Option<String>>> = Default::default();
        let mut context = WebContext::new(Some(data.to_path_buf()));
        let (gone, other) = (wants.clone(), wants.clone());
        let (wake_gone, wake_other) = (wake.clone(), wake);
        let site = |url: &str| url.starts_with("https://") || url.starts_with("http://");
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_https_scheme(true)
            .with_custom_protocol("maquette".to_owned(), move |_, request| {
                let answer = wry::http::Response::builder().header("Content-Security-Policy", RULES).header("Cache-Control", "no-store");
                match served(&folder, request.uri().path()) {
                    Some((bytes, kind)) => answer.header("Content-Type", kind).body(Cow::from(bytes)),
                    None => answer.status(404).body(Cow::from(Vec::new())),
                }.expect("made of fixed headers")
            })
            .with_navigation_handler(move |url| {
                if url.starts_with(HOME) || url == "about:blank" || url.starts_with("about:srcdoc") {
                    return true;
                }
                if site(&url) {
                    *gone.lock().unwrap() = Some(url);
                    wake_gone();
                }
                false
            })
            .with_new_window_req_handler(move |url, _| {
                if site(&url) && !url.starts_with(HOME) {
                    *other.lock().unwrap() = Some(url);
                    wake_other();
                }
                NewWindowResponse::Deny
            })
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_incognito(true)
            .with_devtools(false)
            .with_general_autofill_enabled(false)
            .with_browser_accelerator_keys(false)
            .with_background_color(if dark { (24, 24, 26, 255) } else { (255, 255, 255, 255) })
            .with_visible(false)
            .with_focused(false)
            .with_bounds(place.bounds())
            .with_url(Self::address(file))
            .build_as_child(window)
            .map_err(|problem| problem.to_string())?;
        Ok(Page { view, _context: context, file: file.to_path_buf(), place, corner: 0, seen: false, wants })
    }

    fn address(file: &Path) -> String {
        format!("{HOME}{}", escaped(&file.file_name().unwrap_or_default().to_string_lossy()))
    }

    /// From its start again.
    pub fn restart(&self) {
        let _ = self.view.load_url(&Self::address(&self.file));
    }

    /// The file changed: the same place in the page, with what is new.
    pub fn refresh(&self) {
        let _ = self.view.reload();
    }

    /// `corner` is how round its corners are, in the window's pixels.
    pub fn put(&mut self, place: Place, corner: i32) {
        if (place, corner) == (self.place, self.corner) || self.view.set_bounds(place.bounds()).is_err() {
            return;
        }
        (self.place, self.corner) = (place, corner);
        use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        // Safety: its own window; Windows keeps the region from there.
        unsafe {
            let round = CreateRoundRectRgn(0, 0, place.width as i32 + 1, place.height as i32 + 1, 2 * corner, 2 * corner);
            SetWindowRgn(self.view.hwnd(), Some(round), true);
        }
    }

    pub fn show(&mut self, seen: bool) {
        if seen != self.seen && self.view.set_visible(seen).is_ok() {
            self.seen = seen;
        }
    }

    pub fn seen(&self) -> bool {
        self.seen
    }

    /// A click in our window takes the keyboard back: Windows leaves it with the page.
    pub fn leave(&self) {
        let _ = self.view.focus_parent();
    }

    /// A picture of what it shows, in PNG, once it is made.
    pub fn picture(&self, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        use webview2_com::CapturePreviewCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
        use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
        // Safety: COM calls on the thread the page was made on, with a stream that lives as long as its handler.
        unsafe {
            let Some(stream) = windows::Win32::UI::Shell::SHCreateMemStream(None) else { return done(None) };
            let kept = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |made| {
                let read = || -> windows::core::Result<Vec<u8>> {
                    made?;
                    let mut about = STATSTG::default();
                    kept.Stat(&mut about, STATFLAG_NONAME)?;
                    kept.Seek(0, STREAM_SEEK_SET, None)?;
                    let mut bytes = vec![0u8; about.cbSize as usize];
                    let mut got = 0;
                    kept.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut got)).ok()?;
                    bytes.truncate(got as usize);
                    Ok(bytes)
                };
                done(read().ok());
                Ok(())
            }));
            // Refused, its handler is dropped: whoever waits has a limit.
            let _ = self.view.webview().CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &handler);
        }
    }
}

/// Whether the window the player works in is one of ours: the page has the keyboard, and
/// ours is told that it lost it.
pub fn ours_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut process = 0;
    // Safety: a null window gives no process.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_reads_only_what_a_page_is_made_of_beside_it() {
        let top = std::env::temp_dir().join(format!("atelier-page-{}", std::process::id()));
        let folder = top.join("maquettes");
        std::fs::create_dir_all(folder.join("images")).unwrap();
        for (name, text) in [("menu été.html", "page"), ("images/a.png", "png"), ("notes.txt", "private"), (".env", "secret"), ("../dehors.html", "outside")] {
            std::fs::write(folder.join(name), text).unwrap();
        }
        let page = folder.join("menu été.html");
        assert!(is_page(&page) && !is_page(&folder.join("notes.txt")) && !is_page(&folder.join("none.html")) && !is_page(Path::new(r"\\server\share\a.html")));
        let address = Page::address(&page);
        assert_eq!(address, "https://maquette.localhost/menu%20%C3%A9t%C3%A9.html");
        assert_eq!(served(&folder, &address[HOME.len() - 1..]), Some((b"page".to_vec(), "text/html; charset=utf-8")));
        assert_eq!(served(&folder, "/images/a.png").unwrap().1, "image/png");
        for asked in ["/notes.txt", "/.env", "/../dehors.html", "/%2E%2E/dehors.html", "/..%5Cdehors.html", "/C:/Windows/a.html", "/", "/%zz.html", "/none.html"] {
            assert_eq!(served(&folder, asked), None, "{asked}");
        }
        std::fs::remove_dir_all(top).unwrap();
    }
}
