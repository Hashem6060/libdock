"""Regenerate the PNG/ICO/banner assets from assets/logo.svg.

Requires: pip install pymupdf
Run from the repository root: python assets/build_assets.py
"""
import io
import struct
import pymupdf as fitz

BG = (0x0D / 255, 0x11 / 255, 0x17 / 255)
AMBER = (0xF5 / 255, 0x9E / 255, 0x0B / 255)
WHITE = (0.93, 0.95, 0.97)
MUTED = (0.58, 0.63, 0.69)

logo = fitz.open("assets/logo.svg")
logo_pdf = fitz.open("pdf", logo.convert_to_pdf())


def png(size):
    page = logo[0]
    zoom = size / page.rect.width
    return page.get_pixmap(matrix=fitz.Matrix(zoom, zoom), alpha=True).tobytes("png")


for size in (16, 32, 48, 64, 128, 256, 512):
    with open(f"assets/icon-{size}.png", "wb") as f:
        f.write(png(size))

# Windows .ico with PNG-compressed images.
sizes = (16, 32, 48, 64, 128, 256)
images = [png(s) for s in sizes]
header = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
entries = b""
for s, data in zip(sizes, images):
    entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
with open("assets/libdock.ico", "wb") as f:
    f.write(header + entries + b"".join(images))


def banner(path, width, height, icon_size, title_size, tag_size):
    doc = fitz.open()
    page = doc.new_page(width=width, height=height)
    page.draw_rect(page.rect, color=None, fill=BG)
    # amber trace line along the bottom edge
    page.draw_rect(fitz.Rect(0, height - 10, width, height), color=None, fill=AMBER)
    icon_y = (height - 10 - icon_size) / 2
    left = width * 0.12
    page.show_pdf_page(fitz.Rect(left, icon_y, left + icon_size, icon_y + icon_size), logo_pdf, 0)
    text_x = left + icon_size + width * 0.03
    mid = height / 2 - 5
    page.insert_text((text_x, mid + title_size * 0.15), "libdock", fontname="hebo", fontsize=title_size, color=WHITE)
    page.insert_text((text_x + 4, mid + title_size * 0.15 + tag_size * 2.0),
                     "Search parts. Dock them into KiCad.", fontname="helv", fontsize=tag_size, color=AMBER)
    page.insert_text((text_x + 4, mid + title_size * 0.15 + tag_size * 3.4),
                     "Symbols, footprints and 3D models in one step.", fontname="helv", fontsize=tag_size * 0.8, color=MUTED)
    page.get_pixmap(alpha=False).save(path)


banner("assets/banner.png", 1280, 320, 200, 96, 30)
banner("assets/social-preview.png", 1280, 640, 300, 140, 40)
print("assets written")
