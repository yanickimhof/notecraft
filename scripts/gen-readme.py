# Builds the README pictures (docs/brand) from the app's own screenshots (docs/screenshots). Needs Pillow.
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont
import sys
ROOT = Path(__file__).resolve().parent.parent
SRC, OUT = (Path(a) for a in sys.argv[1:3]) if len(sys.argv) > 2 else (ROOT / "docs/screenshots", ROOT / "docs/brand")
W, H, PAD = 1600, 880, 90

def font(size, bold=False):
    for f in ("/usr/share/fonts/opentype/inter/Inter-SemiBold.otf", "/System/Library/Fonts/Helvetica.ttc", "/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf" % ("-Bold" if bold else "")):
        if Path(f).exists():
            return ImageFont.truetype(f, size, index=1 if bold and f.endswith("ttc") else 0)
    return ImageFont.load_default(size)

def scene(name):
    shot = Image.open(SRC / f"{name}.png").convert("RGBA")
    ww = W - 2 * PAD
    wh = H - PAD
    crop = shot.crop((0, 0, shot.width, min(shot.height, round(shot.width * wh / ww))))
    win = crop.resize((ww, wh), Image.LANCZOS)
    mask = Image.new("L", win.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, ww, wh + 40), 20, fill=255)
    bg = Image.new("RGBA", (W, H), (245, 245, 247, 255))
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((PAD, PAD + 10, PAD + ww, H + 40), 20, fill=(0, 0, 0, 38))
    bg.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(30)))
    bg.paste(win, (PAD, PAD), mask)
    return bg.convert("RGB")

scenes = {"files": "page", "tables": "board", "meetings": "meeting", "private": "ai"}
made = {k: scene(v) for k, v in scenes.items()}
for k, im in made.items():
    im.save(OUT / f"{k}.png", optimize=True)

b = Image.new("RGBA", (660, 132), (0, 0, 0, 0))
d = ImageDraw.Draw(b)
d.rounded_rectangle((0, 0, 659, 131), 66, fill=(0, 113, 227))
d.text((330, 66), "Download for Mac", font=font(48), fill="white", anchor="mm")
b.save(OUT / "download.png", optimize=True)

p = Image.new("RGBA", (660, 132), (0, 0, 0, 0))
d = ImageDraw.Draw(p)
d.rounded_rectangle((2, 2, 657, 129), 64, fill=(255, 255, 255), outline=(0, 113, 227), width=4)
d.text((330, 66), "Download for PC (beta)", font=font(48), fill=(0, 113, 227), anchor="mm")
p.save(OUT / "download-pc.png", optimize=True)

# The pictures of the in-app demo: the useful part of each screenshot, 16:9, large enough to be read.
DEMO = ROOT / "crates/notecraft-app/assets/demo"
CROPS = {  # name: (left, top, width) in pixels of a 1861 wide screenshot
    "page": (262, 200, 1000), "page-dark": (262, 200, 1000), "board": (262, 100, 1500), "card": (430, 60, 1000), "tasks": (430, 100, 1000),
    "meeting": (272, 215, 1180), "ai": (1061, 20, 800),
}
SOURCE = {"tasks": "today"}
if len(sys.argv) <= 3:
    demo_out = DEMO
else:
    demo_out = Path(sys.argv[3])
for name, (x, y, w) in CROPS.items():
    shot = Image.open(SRC / f"{SOURCE.get(name, name)}.png").convert("RGB")
    k = shot.width / 1861
    crop = shot.crop((round(x * k), round(y * k), round((x + w) * k), round((y + w * 9 / 16) * k)))
    crop.resize((1600, 900), Image.LANCZOS).save(demo_out / f"{name}.jpg", quality=88, optimize=True)
