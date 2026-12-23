"""Makes wisp.ico and the README's logo.svg files from the dots of the logo (the same as in src/ui/stage.rs)."""
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
# One quarter of the ring: x, y and radius, for a logo one unit wide.
QUARTER = [(0, .415, .0745), (.187, .370, .0565), (.323, .278, .0495), (.400, .158, .0435), (.428, 0, .0735)]
DOTS = sorted({(sx * x, sy * y, r) for x, y, r in QUARTER for sx in (1, -1) for sy in (1, -1)})


def icon(n):
    """The small version: black dots on a white tile, so it can be made out on any taskbar."""
    k = 16; s = n * k; im = Image.new("RGBA", (s, s)); d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, s - 1, s - 1), s * .22, fill="white")
    # The smallest ones get bigger dots, or they'd be a grey haze.
    size, fat = (.88, 1.18) if n <= 24 else (.82, 1.08) if n <= 48 else (.76, 1)
    for x, y, r in DOTS:
        x, y, r = s * (.5 + x * size), s * (.5 + y * size), s * r * size * fat; d.ellipse((x - r, y - r, x + r, y + r), fill="black")
    return im.resize((n, n), Image.LANCZOS)


if __name__ == "__main__":
    all_ = [icon(n) for n in (256, 64, 48, 40, 32, 24, 20, 16)]
    all_[0].save(HERE / "wisp.ico", append_images=all_[1:], sizes=[i.size for i in all_])
    for name, colour in (("light", "#000"), ("dark", "#d0d0d0")):
        dots = "".join(f'<circle cx="{500 + 1000 * x:.0f}" cy="{500 + 1000 * y:.0f}" r="{1000 * r:.0f}"/>' for x, y, r in DOTS)
        (HERE / f"logo-{name}.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" fill="{colour}">{dots}</svg>\n')
