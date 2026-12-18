import io
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 512
BARS = [(112, 228, 40, 56), (176, 168, 40, 176), (240, 112, 40, 288), (304, 188, 40, 136), (368, 236, 40, 40)]
TOP = (0x3B, 0x4A, 0x7A)
BOTTOM = (0x14, 0x1A, 0x30)
INK = (0xF1, 0xEC, 0xE4, 255)
SCALE = 4
ANDROID_DENSITIES = [("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)]


def render(px):
    big = SIZE * SCALE
    gradient = Image.new("RGBA", (big, big))
    pixels = gradient.load()
    for y in range(big):
        for x in range(big):
            t = (x + y) / (2 * (big - 1))
            pixels[x, y] = tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM)) + (255,)
    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, big - 1, big - 1), radius=112 * SCALE, fill=255)
    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    image.paste(gradient, (0, 0), mask)
    draw = ImageDraw.Draw(image)
    for x, y, w, h in BARS:
        draw.rounded_rectangle((x * SCALE, y * SCALE, (x + w) * SCALE - 1, (y + h) * SCALE - 1), radius=w * SCALE // 2, fill=INK)
    return image.resize((px, px), Image.LANCZOS)


def png(px):
    buf = io.BytesIO()
    render(px).save(buf, "PNG")
    return buf.getvalue()


def write_ico(path):
    sizes = [16, 24, 32, 48, 64, 128, 256]
    render(256).save(path, format="ICO", sizes=[(s, s) for s in sizes])


def write_icns(path):
    kinds = [(b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)]
    body = b""
    for tag, px in kinds:
        data = png(px)
        body += tag + struct.pack(">I", len(data) + 8) + data
    path.write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)


def main():
    root = Path(sys.argv[1])
    (root / "packaging/windows").mkdir(parents=True, exist_ok=True)
    (root / "packaging/macos").mkdir(parents=True, exist_ok=True)
    write_ico(root / "packaging/windows/icon.ico")
    write_icns(root / "packaging/macos/icon.icns")
    (root / "packaging/linux").mkdir(parents=True, exist_ok=True)
    (root / "packaging/linux/tunebench.png").write_bytes(png(256))
    for density, px in ANDROID_DENSITIES:
        folder = root / f"packaging/android/res/mipmap-{density}"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "ic_launcher.png").write_bytes(png(px))


main()
