"""Writes Cartwave's macOS app icon (an .icns) from the locked icon board.

The drawing is column A of docs/design/meeting-2026-11-26/cartwave-icon.html
("Chip, refined", VISION.md "App icon"): its 256 px SVG for 64 px and up, its
simplified 32 px SVG for 32 px and below. Each is placed on Apple's macOS app
icon grid (the body 824 of 1024, centered, transparent around it) and rendered
by rsvg-convert, then packed as PNG entries in one .icns.

    python3 tools/assets/make_icns.py [out.icns]   (default assets/icons/Cartwave.icns)

Needs rsvg-convert (librsvg) on PATH; nothing else beyond Python's standard library.
"""
import os, re, struct, subprocess, sys, tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
BOARD = os.path.join(ROOT, "docs", "design", "meeting-2026-11-26", "cartwave-icon.html")
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "assets", "icons", "Cartwave.icns")

# The icon grid: a 1024 canvas, the body 824 at (100, 100).
CANVAS, BODY, MARGIN = 1024, 824, 100

# (type, pixels); the simplified drawing at 32 px and below (VISION.md).
ENTRIES = [
    (b"icp4", 16), (b"icp5", 32), (b"ic11", 32), (b"ic12", 64),
    (b"ic07", 128), (b"ic13", 256), (b"ic08", 256),
    (b"ic14", 512), (b"ic09", 512), (b"ic10", 1024),
]


def column_a():
    """Column A's full (256 px) and simplified (32 px) SVGs from the board."""
    html = open(BOARD, encoding="utf-8").read()
    start = html.index("A · Chip, refined")
    end = html.index("B · Cartridge")
    svgs = re.findall(r"<svg\b.*?</svg>", html[start:end], re.S)
    full = next(s for s in svgs if s.startswith('<svg width="256"'))
    small = next(s for s in svgs if s.startswith('<svg width="32"'))
    return full, small


def on_grid(svg):
    inner = re.sub(r'^<svg width="\d+" height="\d+"', f'<svg x="{MARGIN}" y="{MARGIN}" width="{BODY}" height="{BODY}"', svg, count=1)
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{CANVAS}" height="{CANVAS}" viewBox="0 0 {CANVAS} {CANVAS}">{inner}</svg>'


def render(svg, px, tmp):
    src = os.path.join(tmp, "icon.svg")
    with open(src, "w", encoding="utf-8") as f:
        f.write(svg)
    return subprocess.run(["rsvg-convert", "-w", str(px), "-h", str(px), "-f", "png", src], check=True, capture_output=True).stdout


def main():
    full, small = column_a()
    with tempfile.TemporaryDirectory() as tmp:
        pngs = {}
        body = b""
        for kind, px in ENTRIES:
            drawing = small if px <= 32 else full
            key = (px, drawing is small)
            if key not in pngs:
                pngs[key] = render(on_grid(drawing), px, tmp)
            png = pngs[key]
            body += kind + struct.pack(">I", len(png) + 8) + png
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "wb") as f:
        f.write(b"icns" + struct.pack(">I", len(body) + 8) + body)
    print(f"{OUT}: {len(body) + 8} bytes, {len(ENTRIES)} images")


if __name__ == "__main__":
    main()
