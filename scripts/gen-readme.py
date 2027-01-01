# Builds the README pictures (docs/brand) from the app's own screenshots (docs/screenshots). Needs Pillow.
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont
import sys
ROOT = Path(__file__).resolve().parent.parent
SRC, OUT = (Path(a) for a in sys.argv[1:3]) if len(sys.argv) > 2 else (ROOT / "docs/screenshots", ROOT / "docs/brand")
W, H, PAD, BAR = 1600, 1040, 70, 64

def font(size, bold=False):
    for f in ("/System/Library/Fonts/Helvetica.ttc", "/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf" % ("-Bold" if bold else "")):
        if Path(f).exists():
            return ImageFont.truetype(f, size, index=1 if bold and f.endswith("ttc") else 0)
    return ImageFont.load_default(size)

def background():
    g = Image.new("RGB", (2, 2))
    g.putdata([(63, 94, 251), (139, 92, 246), (37, 99, 235), (14, 165, 233)])
    return g.resize((W, H), Image.BILINEAR).convert("RGBA")

def scene(name, caption):
    shot = Image.open(SRC / f"{name}.png").convert("RGBA")
    ww = W - 2 * PAD
    wh = H - 130
    crop = shot.crop((0, 0, shot.width, min(shot.height, round(shot.width * wh / ww))))
    win = crop.resize((ww, wh), Image.LANCZOS)
    mask = Image.new("L", win.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, ww, wh + 30), 18, fill=255)
    bg = background()
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((PAD, 150, PAD + ww, H + 30), 18, fill=(10, 10, 40, 120))
    bg.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(28)))
    bg.paste(win, (PAD, 130), mask)
    d = ImageDraw.Draw(bg)
    d.text((W / 2, 68), caption, font=font(46, True), fill="white", anchor="mm")
    return bg.convert("RGB")

scenes = {
    "files": ("page", "Write. Your pages stay plain files."),
    "tables": ("board", "One database, five views."),
    "meetings": ("meeting", "Meetings become decisions and actions."),
    "private": ("ai", "AI that can stay on your Mac."),
}
made = {k: scene(*v) for k, v in scenes.items()}
for k, im in made.items():
    im.save(OUT / f"{k}.png", optimize=True)
frames = [im.resize((1200, 780), Image.LANCZOS).quantize(colors=256, method=Image.MEDIANCUT, dither=Image.Dither.NONE) for im in (made[k] for k in ("meetings", "files", "tables", "private"))]
frames[0].save(OUT / "tour.gif", save_all=True, append_images=frames[1:], duration=2600, loop=0, optimize=True)

b = Image.new("RGBA", (660, 132), (0, 0, 0, 0))
d = ImageDraw.Draw(b)
d.rounded_rectangle((0, 0, 659, 131), 34, fill=(37, 99, 235))
d.text((330, 66), "Download for Mac", font=font(52, True), fill="white", anchor="mm")
b.save(OUT / "download.png", optimize=True)
