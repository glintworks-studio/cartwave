"""Writes Cartwave's Linux app icons (two SVGs) from the locked icon board.

The drawing is column A of docs/design/meeting-2026-11-26/cartwave-icon.html
("Chip, refined", VISION.md "App icon"), the same source as the macOS icon
(tools/assets/make_icns.py): its full drawing for 48 px and up, its simplified
drawing for 32 px and below. Each is placed on a square canvas with a small
transparent margin (the body 448 of 512, centered), as Linux app launchers
show icons edge to edge.

    python3 packaging/linux/make_icons.py

writes assets/icons/cartwave.svg (full) and assets/icons/cartwave-small.svg
(simplified). Nothing beyond Python's standard library; build-appimage.sh
renders the PNG sizes from these.
"""
import os, re

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
BOARD = os.path.join(ROOT, "docs", "design", "meeting-2026-11-26", "cartwave-icon.html")
OUT = os.path.join(ROOT, "assets", "icons")

# A 512 canvas, the body 448 at (32, 32).
CANVAS, BODY, MARGIN = 512, 448, 32


def column_a():
    """Column A's full (256 px) and simplified (32 px) SVGs from the board."""
    html = open(BOARD, encoding="utf-8").read()
    start = html.index("A · Chip, refined")
    end = html.index("B · Cartridge")
    svgs = re.findall(r"<svg\b.*?</svg>", html[start:end], re.S)
    full = next(s for s in svgs if s.startswith('<svg width="256"'))
    small = next(s for s in svgs if s.startswith('<svg width="32"'))
    return full, small


def on_canvas(svg):
    inner = re.sub(r'^<svg width="\d+" height="\d+"', f'<svg x="{MARGIN}" y="{MARGIN}" width="{BODY}" height="{BODY}"', svg, count=1)
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{CANVAS}" height="{CANVAS}" viewBox="0 0 {CANVAS} {CANVAS}">{inner}</svg>\n'


def main():
    full, small = column_a()
    os.makedirs(OUT, exist_ok=True)
    for name, svg in (("cartwave.svg", full), ("cartwave-small.svg", small)):
        path = os.path.join(OUT, name)
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(on_canvas(svg))
        print(f"{os.path.relpath(path, ROOT)}: {os.path.getsize(path)} bytes")


if __name__ == "__main__":
    main()
