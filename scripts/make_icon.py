"""Draws the rhombus: the tray mask and the exe icon. Run: python scripts/make_icon.py"""
from pathlib import Path
from PIL import Image, ImageDraw

assets = Path(__file__).resolve().parent.parent / "assets"
SIDE = 2048
middle, reach = SIDE / 2, SIDE / 2 * 1.02  # a little over the edge, so the corners are not too thin
mask = Image.new("L", (SIDE, SIDE), 0)
corners = [(middle, middle - reach), (middle + reach, middle), (middle, middle + reach), (middle - reach, middle)]
ImageDraw.Draw(mask).polygon(corners, fill=255)

(assets / "icon-mask-32.bin").write_bytes(mask.resize((32, 32), Image.LANCZOS).tobytes())

big = Image.new("RGBA", (256, 256), (0x61, 0xBB, 0x46, 0))
big.putalpha(mask.resize((256, 256), Image.LANCZOS))
big.save(assets / "app.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 256)])
