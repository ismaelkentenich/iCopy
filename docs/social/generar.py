"""Generates README social media images from the real app window.

Renders the main window with sample data (`cargo run --example window_demo`, nothing
personal) and composites it over a gradient background:

  icopy-social.png         1920×1080 (16:9)
  icopy-social-square.png  1080×1080
  panel-oscuro.png / panel-claro.png  Home tab, dark and light (1.5x)

Usage (from any directory; requires Rust and Pillow, Windows-only due to fonts and GDI):
  python docs/social/generar.py
"""
import random
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
CRATE = ROOT / "icopia"
FONTS = CRATE / "assets" / "fonts"

TITLE = "iCopy"
TAGLINE = ["Your iCloud photos, on your PC.", "Complete, verified, and uninterrupted."]
POINTS = [
    ("Every original", "photos, videos, and Live Photos, by year and month"),
    ("Every file verified", "size, structure, and SHA-256, on one disk or two"),
    ("Never loses track", "resumes after interruptions and restarts"),
]
FOOTER = "For Windows and Mac (beta)  ·  Open source (MIT)  ·  github.com/Z1Code/iCopy"


def font(name, size):
    return ImageFont.truetype(str(FONTS / name), size)


def window(scale, theme, size=(1016, 720)):
    """Capture of the Home tab during a backup, in English."""
    name = "backup_copying"
    with tempfile.TemporaryDirectory() as d:
        subprocess.run(
            ["cargo", "run", "-q", "--example", "window_demo", "--", d, str(scale), theme, "en", *map(str, size), name],
            cwd=CRATE, check=True, stdout=subprocess.DEVNULL,
        )
        with Image.open(Path(d) / f"{name}.png") as im:
            return im.convert("RGBA")


def rounded_mask(w, h, r, ss=4):
    m = Image.new("L", (w * ss, h * ss), 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, w * ss - 1, h * ss - 1), r * ss, fill=255)
    return m.resize((w, h), Image.LANCZOS)


def background(w, h, halo_box):
    """Deep green gradient (the app's color) with two soft halos and ultra-fine grain (prevents banding)."""
    top, bottom = (13, 36, 27), (6, 13, 10)
    base = Image.new("RGB", (1, 256))
    for y in range(256):
        t = y / 255
        base.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)))
    im = base.resize((w, h), Image.BICUBIC).convert("RGBA")
    halo = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(halo)
    d.ellipse(halo_box, fill=(38, 160, 105, 95))
    d.ellipse((-w * 0.20, -h * 0.45, w * 0.40, h * 0.40), fill=(30, 120, 140, 60))
    halo = halo.filter(ImageFilter.GaussianBlur(min(w, h) * 0.22))
    im = Image.alpha_composite(im, halo)
    rnd = random.Random(7)
    grain = Image.frombytes("L", (w, h), bytes(rnd.randrange(123, 133) for _ in range(w * h)))
    gray = Image.merge("RGB", (grain, grain, grain))
    im = ImageChops.add(im.convert("RGB"), gray, scale=1.0, offset=-128)
    return im.convert("RGBA")


def paste_window(canvas, window, x, y, radius):
    """Window with rounded corners, subtle border, and soft drop shadow."""
    w, h = window.size
    m = rounded_mask(w, h, radius)
    shadow = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    for offset, blur, alpha in ((int(h * 0.05), int(h * 0.07), 150), (int(h * 0.01), int(h * 0.015), 110)):
        layer = Image.new("RGBA", (w, h), (0, 0, 0, alpha))
        s = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
        s.paste(layer, (x, y + offset), m)
        shadow = Image.alpha_composite(shadow, s.filter(ImageFilter.GaussianBlur(blur)))
    canvas.alpha_composite(shadow)
    v = window.copy()
    v.putalpha(m)
    canvas.alpha_composite(v, (x, y))
    border = Image.new("RGBA", (w * 4, h * 4), (0, 0, 0, 0))
    ImageDraw.Draw(border).rounded_rectangle((0, 0, w * 4 - 1, h * 4 - 1), radius * 4, outline=(255, 255, 255, 40), width=4)
    canvas.alpha_composite(border.resize((w, h), Image.LANCZOS), (x, y))


def app_icon(size):
    ico = Image.open(CRATE / "assets" / "icopia.ico")
    ico.size = (256, 256)
    return ico.convert("RGBA").resize((size, size), Image.LANCZOS)


def check(d, cx, cy, r, ss=1):
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(38, 160, 105, 255))
    p = [(cx - r * 0.42, cy + r * 0.02), (cx - r * 0.10, cy + r * 0.34), (cx + r * 0.45, cy - r * 0.30)]
    d.line(p, fill=(255, 255, 255, 255), width=max(2, int(r * 0.24)), joint="curve")


def smooth_check(canvas, cx, cy, r):
    ss = 4
    layer = Image.new("RGBA", (r * 2 * ss + 8, r * 2 * ss + 8), (0, 0, 0, 0))
    c = r * ss + 4
    check(ImageDraw.Draw(layer), c, c, r * ss)
    layer = layer.resize((layer.width // ss, layer.height // ss), Image.LANCZOS)
    canvas.alpha_composite(layer, (cx - layer.width // 2, cy - layer.height // 2))


def landscape(window):
    W, H = 1920, 1080
    im = background(W, H, (W * 0.50, H * 0.05, W * 1.05, H * 0.95))
    d = ImageDraw.Draw(im)
    vx = W - window.width - 60
    vy = (H - window.height) // 2
    paste_window(im, window, vx, vy, 18)

    x = 90
    side = 100
    f_title = font("Inter-SemiBold.ttf", 98)
    f_tagline = font("Inter-Regular.ttf", 32)
    f_point = font("Inter-SemiBold.ttf", 28)
    f_sub = font("Inter-Regular.ttf", 21)
    f_footer = font("Inter-Regular.ttf", 16)

    y = 200
    im.alpha_composite(app_icon(side), (x, y + 4))
    d.text((x + side + 30, y + side // 2 + 4), TITLE, font=f_title, fill=(255, 255, 255), anchor="lm")
    y += side + 58
    for line in TAGLINE:
        d.text((x, y), line, font=f_tagline, fill=(214, 236, 225), anchor="la")
        y += 46
    y += 58
    for title, sub in POINTS:
        smooth_check(im, x + 18, y + 20, 17)
        d.text((x + 56, y + 20), title, font=f_point, fill=(255, 255, 255), anchor="lm")
        d.text((x + 56, y + 58), sub, font=f_sub, fill=(158, 186, 172), anchor="lm")
        y += 108
    d.text((x, vy + window.height), FOOTER, font=f_footer, fill=(124, 154, 140), anchor="ld")
    return im.convert("RGB")


def square(window):
    W = H = 1080
    im = background(W, H, (W * 0.12, H * 0.30, W * 0.88, H * 1.05))
    d = ImageDraw.Draw(im)
    f_title = font("Inter-SemiBold.ttf", 68)
    f_tagline = font("Inter-Regular.ttf", 26)
    side = 72
    title_width = d.textlength(TITLE, font=f_title)
    total = side + 22 + title_width
    x0 = int((W - total) / 2)
    y = 56
    im.alpha_composite(app_icon(side), (x0, y))
    d.text((x0 + side + 22, y + side // 2 + 2), TITLE, font=f_title, fill=(255, 255, 255), anchor="lm")
    y += side + 26
    d.text((W / 2, y), " ".join(TAGLINE), font=f_tagline, fill=(214, 236, 225), anchor="ma")
    y += 44
    vy = (y + H - window.height) // 2
    paste_window(im, window, (W - window.width) // 2, vy, 14)
    return im.convert("RGB")


def main():
    landscape(window(1.1, "dark")).save(HERE / "icopy-social.png", optimize=True)
    square(window(1.3, "dark", size=(760, 604))).save(HERE / "icopy-social-square.png", optimize=True)
    for theme, suffix in (("dark", "oscuro"), ("light", "claro")):
        window(1.5, theme).convert("RGB").save(HERE / f"panel-{suffix}.png", optimize=True)
    print("Done:", ", ".join(p.name for p in sorted(HERE.glob("*.png"))))


if __name__ == "__main__":
    main()
