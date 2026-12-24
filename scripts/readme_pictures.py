"""Puts the README pictures together from what `cargo test docs_pictures -- --ignored` drew.

    python scripts/readme_pictures.py <folder with the drawn pictures>

Needs Pillow. Writes to docs/images. The pictures show made-up data only.
"""
import glob
import os
import sys

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

SRC = sys.argv[1]
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "docs", "images")
FONTS = os.path.join(os.environ.get("WINDIR", r"C:\Windows"), "Fonts")

WINDOW = (232, 236, 217)
LINE = (210, 214, 192)
TEXT = (38, 38, 36)
MUTED = (87, 89, 80)

SHOTS = ["home", "home-job", "permission", "first-start", "setup", "activity",
         "rules", "memory", "voice", "settings", "home-dark"]


def path(name):
    return os.path.join(SRC, name + ".png")


def save_small(img, name):
    img = img.convert("RGB").quantize(colors=256, method=Image.MEDIANCUT, dither=Image.NONE)
    img.save(os.path.join(OUT, name + ".png"), optimize=True)


def logo():
    star = Image.open(path("star")).convert("RGBA")
    # the box of everything that can be seen, the soft shadow included
    box = star.split()[3].point(lambda a: 255 if a > 4 else 0).getbbox()
    star = star.crop(box)
    side = max(star.size)
    square = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    square.paste(star, ((side - star.width) // 2, (side - star.height) // 2))
    return square


def bubble():
    frames = [Image.open(f).convert("RGB") for f in sorted(glob.glob(os.path.join(SRC, "bubble-*.png")))]
    bg = Image.new("RGB", frames[0].size, frames[0].getpixel((0, 0)))
    # one crop for every frame: the largest the shape ever gets
    boxes = [ImageChops.difference(f, bg).getbbox() for f in frames]
    half = frames[0].width // 2
    reach = max(max(half - b[0], half - b[1], b[2] - half, b[3] - half) for b in boxes if b) + 12
    frames = [f.crop((half - reach, half - reach, half + reach, half + reach)) for f in frames]
    # one palette for all frames, so that still parts do not shimmer
    strip = Image.new("RGB", (frames[0].width * 8, frames[0].height))
    for i in range(8):
        strip.paste(frames[i * len(frames) // 8], (i * frames[0].width, 0))
    palette = strip.quantize(colors=256, method=Image.MEDIANCUT, dither=Image.NONE)
    frames = [f.quantize(palette=palette, dither=Image.NONE) for f in frames]
    frames[0].save(os.path.join(OUT, "bubble.gif"), save_all=True, append_images=frames[1:],
                   duration=40, loop=0, optimize=False, disposal=1)


def font(name, size):
    return ImageFont.truetype(os.path.join(FONTS, name), size)


def banner(star):
    w, h = 1600, 640
    img = Image.new("RGB", (w, h), WINDOW)
    shot = Image.open(path("home")).convert("RGB")
    sh = 540
    shot = shot.resize((shot.width * sh // shot.height, sh), Image.LANCZOS)
    x, y = w - shot.width - 50, (h - sh) // 2

    mask = Image.new("L", (shot.width * 4, sh * 4), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, mask.width - 1, mask.height - 1), 72, fill=255)
    mask = mask.resize(shot.size, Image.LANCZOS)

    # a soft shadow in the hue of the background
    shadow = Image.new("L", (w, h), 0)
    shadow.paste(mask.point(lambda a: a * 70 // 255), (x, y + 10))
    shadow = shadow.filter(ImageFilter.GaussianBlur(18))
    img.paste(Image.new("RGB", (w, h), (120, 130, 85)), (0, 0), shadow)
    edge = mask.resize((shot.width + 4, sh + 4), Image.LANCZOS)
    img.paste(Image.new("RGB", edge.size, LINE), (x - 2, y - 2), edge)
    img.paste(shot, (x, y), mask)

    d = ImageDraw.Draw(img)
    left = 72
    mark = star.resize((190, 190), Image.LANCZOS)
    img.paste(mark, (left - 16, 96), mark)
    d.text((left, 286), "Brian", font=font("seguisb.ttf", 108), fill=TEXT)
    for i, line in enumerate(["Say it. Brian does it", "on your screen."]):
        d.text((left, 428 + i * 54), line, font=font("segoeui.ttf", 44), fill=MUTED)
    assert left + d.textlength("Say it. Brian does it", font=font("segoeui.ttf", 44)) < x - 30
    img.save(os.path.join(OUT, "banner.png"), optimize=True)  # full colour: the star is all soft shades


os.makedirs(OUT, exist_ok=True)
for shot_name in SHOTS:
    save_small(Image.open(path(shot_name)), shot_name)
mark = logo()
mark.resize((280, 280), Image.LANCZOS).save(os.path.join(OUT, "logo.png"), optimize=True)
bubble()
banner(mark)
total = 0
for f in sorted(os.listdir(OUT)):
    n = os.path.getsize(os.path.join(OUT, f))
    total += n
    print("%8d  %s" % (n, f))
print("%8d  total" % total)
