"""Makes all icons of the app from the two drawings in `ui/app`. Run it again if they change.

    pip install -r ui/tests/requirements.txt
    python desktop/icons/make.py

The drawing `icon.svg` has too many lines for very small sizes, so those are made from `icon-small.svg`.
"""

import base64
import os
import struct
from pathlib import Path

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
DRAWINGS = HERE.parents[1] / "ui" / "app"
BROWSER = os.environ.get("MYTOPUS_UI_BROWSER", "msedge" if os.name == "nt" else "chromium")

LARGE, SMALL = "icon.svg", "icon-small.svg"
# On a Mac, every icon has some free space around it.
MAC_PART = 824 / 1024
MAC_KINDS = {
    b"icp4": 16, b"icp5": 32, b"ic11": 32, b"ic12": 64, b"ic07": 128, b"ic08": 256, b"ic13": 256, b"ic09": 512,
    b"ic14": 512, b"ic10": 1024,
}

# The pixels themselves are only needed for the small layers. As a list they are very long.
DRAW = """async ([source, size, part]) => {
  const image = new Image();
  image.src = source;
  await image.decode();
  const canvas = Object.assign(document.createElement('canvas'), { width: size, height: size });
  const pen = canvas.getContext('2d');
  const edge = size * (1 - part) / 2;
  pen.drawImage(image, edge, edge, size * part, size * part);
  const pixels = size < 256 ? [...pen.getImageData(0, 0, size, size).data] : [];
  return [canvas.toDataURL('image/png').split(',')[1], pixels];
}"""


def windows_layer(size, png, pixels):
    """Small layers are plain pixels from the bottom to the top, because old programs only know those."""
    if size == 256:
        return png
    rows = [pixels[y * size * 4 : (y + 1) * size * 4] for y in reversed(range(size))]
    colors = b"".join(bytes((r[i + 2], r[i + 1], r[i], r[i + 3])) for r in rows for i in range(0, size * 4, 4))
    # Which pixels are empty, once more, for programs that do not know transparency.
    width = (size + 31) // 32 * 4
    empty = b"".join(
        int("".join("01"[r[i + 3] == 0] for i in range(0, size * 4, 4)).ljust(width * 8, "0"), 2).to_bytes(width, "big")
        for r in rows
    )
    return struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, len(colors + empty), 0, 0, 0, 0) + colors + empty


def windows_icon(layers):
    start = 6 + 16 * len(layers)
    head, body = struct.pack("<HHH", 0, 1, len(layers)), b""
    for size, data in layers:
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), start + len(body))
        body += data
    return head + body


def mac_icon(layers):
    body = b"".join(kind + struct.pack(">I", len(png) + 8) + png for kind, png in layers)
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def main():
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel=None if BROWSER == "chromium" else BROWSER)
        page = browser.new_page()

        def draw(name, size, part=1.0):
            drawing = base64.b64encode((DRAWINGS / name).read_bytes()).decode()
            png, pixels = page.evaluate(DRAW, [f"data:image/svg+xml;base64,{drawing}", size, part])
            return base64.b64decode(png), bytes(pixels)

        for file, name, size in [
            ("tray.png", SMALL, 32),
            ("32x32.png", SMALL, 32),
            ("128x128.png", LARGE, 128),
            ("128x128@2x.png", LARGE, 256),
        ]:
            (HERE / file).write_bytes(draw(name, size)[0])
        layers = [(size, SMALL if size < 48 else LARGE) for size in (16, 20, 24, 32, 48, 64, 256)]
        icon = windows_icon([(size, windows_layer(size, *draw(name, size))) for size, name in layers])
        (HERE / "icon.ico").write_bytes(icon)
        icon = mac_icon([(kind, draw(LARGE, size, MAC_PART)[0]) for kind, size in MAC_KINDS.items()])
        (HERE / "icon.icns").write_bytes(icon)
        browser.close()


if __name__ == "__main__":
    main()
