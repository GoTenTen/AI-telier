"""Draws the program's icon, assets/Ai-telier.ico, from the measures of src/ui/opening.rs.

    python tools/icon.py [preview.png]

The small sizes have measures of their own: their openings fall on whole pixels.
"""
import math
import pathlib
import sys

from PIL import Image, ImageDraw

NIGHT, WHITE, BLUE, EDGE = (9, 8, 8), (250, 249, 247), (79, 116, 255), (74, 71, 69)
FINE = 16  # each pixel is drawn this many times finer
# size: (pixels for one measure of the hexagon, half a bar's width, where a bar ends, how round it is)
SMALL = {16: (1.95, 1, 5, 0.1), 20: (2.4, 1, 6, 0.15), 24: (2.85, 1, 7, 0.2), 32: (3.6, 2, 9, 0.4), 40: (4.4, 2, 11, 0.5)}


def icon(size):
    unit = size / 9.4
    hexagon, half, end, soft = SMALL.get(size, (unit, unit / 2, unit * 2.5, unit * 0.15))
    whole, middle = size * FINE, size * FINE / 2 - 0.5  # a pixel is drawn from its middle

    def shape(points, by):
        """A convex shape in pixels from the middle, made `by` larger, its corners round."""
        mask = Image.new('L', (whole, whole), 0)
        pen, by = ImageDraw.Draw(mask), by * FINE
        spots = [(middle + x * FINE, middle + y * FINE) for x, y in points]
        pen.polygon(spots, fill=255)
        for (ax, ay), (bx, by_) in zip(spots, spots[1:] + spots[:1]):
            long = math.hypot(bx - ax, by_ - ay) or 1
            nx, ny = (by_ - ay) / long * by, (ax - bx) / long * by
            pen.polygon([(ax + nx, ay + ny), (bx + nx, by_ + ny), (bx - nx, by_ - ny), (ax - nx, ay - ny)], fill=255)
            pen.ellipse((ax - by, ay - by, ax + by, ay + by), fill=255)
        return mask

    picture = Image.new('RGBA', (whole, whole), (0, 0, 0, 0))
    pen = ImageDraw.Draw(picture)
    pen.rounded_rectangle((0, 0, whole - 1, whole - 1), whole * 0.223, fill=EDGE)
    line = max(size * 0.011, 0.5) * FINE
    pen.rounded_rectangle((line, line, whole - 1 - line, whole - 1 - line), whole * 0.223 - line, fill=NIGHT)

    reach = (3.82 - 0.75 / math.cos(math.pi / 6)) * hexagon
    corners = [(reach * math.cos(n * math.pi / 3), reach * math.sin(n * math.pi / 3)) for n in range(6)]
    picture.paste(WHITE, (0, 0), shape(corners, 0.75 * hexagon))

    bend, side = 2 * half - soft, half - soft
    first = math.pi / 2 + math.asin(soft / bend)
    up = [(-side, -end + soft), (side, -end + soft)]
    up += [(half + bend * math.cos(a), -3 * half + bend * math.sin(a)) for a in (first + (math.pi - first) * n / 40 for n in range(41))]
    right = [(-y, -x) for x, y in up]
    for bar, colour in ((up, NIGHT), ([(-x, -y) for x, y in up], NIGHT), ([(-x, -y) for x, y in right], NIGHT), (right, BLUE)):
        picture.paste(colour, (0, 0), shape(bar, soft))
    return picture.resize((size, size), Image.BOX)


if __name__ == '__main__':
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    icons = [icon(size) for size in sizes]
    target = pathlib.Path(__file__).resolve().parent.parent / 'assets' / 'Ai-telier.ico'
    icons[-1].save(target, sizes=[(size, size) for size in sizes], append_images=icons[:-1])
    if len(sys.argv) > 1:
        sheet = Image.new('RGB', (1300, 640), (32, 32, 32))
        sheet.paste((240, 240, 240), (0, 320, 1300, 640))
        for top in (20, 340):
            left = 20
            for picture in icons[:-1]:
                sheet.paste(picture, (left, top), picture)
                left += picture.width + 14
            for at, picture in enumerate((icons[0], icons[2], icons[3])):
                near = picture.resize((picture.width * (144 // picture.width),) * 2, Image.NEAREST)
                sheet.paste(near, (20 + at * 160, top + 140), near)
            sheet.paste(icons[-1], (980, top), icons[-1])
        sheet.save(sys.argv[1])
