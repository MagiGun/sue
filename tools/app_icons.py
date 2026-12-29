"""Build the shipped app icons and the logos Sue shows inside its windows from
the editable SVGs. Run from the source tree.

The drawings have no background. A thin see-through edge around the shape
turns gray on a light taskbar and vanishes on a dark one. Sue's own logos
leave it out. Only macOS, iOS and Android, which put a plate behind every
icon, get a tile.

Rendering uses resvg-py 0.6.0. FFmpeg with libjxl encodes the lossless
1024-pixel JPEG XL and the opaque iOS PNGs. No raster source images,
fonts or network requests.
"""
import os
from pathlib import Path
import struct
import subprocess
import xml.etree.ElementTree as xml

import resvg_py

ROOT = Path(__file__).resolve().parents[1]
FOLDER = ROOT / "assets" / "icons"
# The Windows taskbar shows 24 points: 24, 30, 36, 48, 60 and 72 pixels.
SIZES = (16, 20, 24, 28, 30, 32, 36, 40, 48, 60, 64, 72, 96, 128, 256)
# The bolder drawing serves every size up to this one.
BOLD = 48
ART = ("plume", "single-turn", "nocturne", "daybreak")
SVG = "http://www.w3.org/2000/svg"
xml.register_namespace("", SVG)


def source(name, small):
    if small:
        stem = name + "-small"
    else:
        stem = "sue_icon" if name == "plume" else name
    path = FOLDER / (stem + ".svg")
    root = xml.parse(path).getroot()
    if len(set(root.get("viewBox").split()[2:])) != 1:
        raise ValueError(f"Unexpected artboard on {path}")
    for node in root.iter():
        if node.tag.rsplit("}", 1)[-1] not in {
            "svg", "title", "desc", "defs", "g", "linearGradient",
            "radialGradient", "stop", "path", "circle", "rect", "ellipse",
            "clipPath", "mask", "use",
        } or any(value.startswith(("data:", "file:", "http:", "https:"))
                 for value in node.attrib.values()):
            raise ValueError(f"Expected self-contained vector shapes in {path}")
    return path


def render(root, size):
    data = resvg_py.svg_to_bytes(
        svg_string=xml.tostring(root, encoding="unicode"),
        width=size, height=size, skip_system_fonts=True,
    )
    if struct.unpack(">II", data[16:24]) != (size, size):
        raise ValueError(f"Wrong dimensions at {size}")
    return data


def art(name, size, edge):
    root = xml.parse(source(name, size <= BOLD)).getroot()
    line = root.find(f"{{{SVG}}}path[@id='edge']")
    if line is None:
        raise ValueError(f"No edge on {name}")
    if not edge:
        root.remove(line)
    return root


def png(name, size):
    return render(art(name, size, edge=True), size)


def logo(name, size):
    return render(art(name, size, edge=False), size)


def tiled(name, size, corner):
    """The drawing on its slate tile, for systems that show a plate."""
    root = art(name, size, edge=False)
    root.set("viewBox", "0 0 576 576")
    slate = xml.SubElement(root.find(f"{{{SVG}}}defs"), f"{{{SVG}}}linearGradient", {
        "id": "slate", "x1": "0.35", "y1": "0", "x2": "0.65", "y2": "1"})
    xml.SubElement(slate, f"{{{SVG}}}stop", {"offset": "0", "stop-color": "#202126"})
    xml.SubElement(slate, f"{{{SVG}}}stop", {"offset": "1", "stop-color": "#0c0c0f"})
    after = list(root).index(root.find(f"{{{SVG}}}defs")) + 1
    root.insert(after, xml.Element(f"{{{SVG}}}rect", {
        "width": "576", "height": "576", "rx": str(corner), "fill": "url(#slate)"}))
    return root


def adaptive_svg(name):
    root = xml.parse(source(name, False)).getroot()
    edge = root.find(f"{{{SVG}}}path[@id='edge']")
    if edge is not None:
        root.remove(edge)
    # Android supplies the background. Centre the 576-unit design in a
    # 108dp layer. Its most distant tip sits just inside the 66dp diameter
    # safe circle at every dpi.
    root.set("viewBox", "-180 -180 936 936")
    return xml.tostring(root, encoding="unicode")


def launcher_png(svg, size, opaque=False):
    data = resvg_py.svg_to_bytes(
        svg_string=svg, width=size, height=size, skip_system_fonts=True,
        background="#16171b" if opaque else None,
    )
    if opaque:
        # Even a completely filled SVG comes from resvg as RGBA. Encode
        # RGB explicitly for iOS, preserving dimensions and color samples.
        data = subprocess.run(
            [os.environ.get("FFMPEG", "ffmpeg"), "-loglevel", "error",
             "-threads", "1", "-i", "pipe:0", "-frames:v", "1", "-threads",
             "1", "-c:v", "png", "-pix_fmt", "rgb24", "-f", "image2pipe",
             "pipe:1"],
            input=data, stdout=subprocess.PIPE, check=True,
        ).stdout
    # IHDR width, height, bit depth and color type (2 RGB, 6 RGBA).
    if struct.unpack(">IIBB", data[16:26]) != (size, size, 8, 2 if opaque else 6):
        raise ValueError(f"Wrong launcher PNG format at {size}")
    return data


def package_icons():
    android = ROOT / "packaging" / "android" / "res" / "mipmap-xxxhdpi"
    ios = ROOT / "packaging" / "ios" / "icons"
    # macOS keeps the rounded tile. Its two smallest sizes use the bold drawing.
    outputs = {FOLDER / f"sue_tile_{size}.png": render(tiled("plume", size, 165), size)
               for size in (16, 32, 1024)}
    for role, name in (("foreground", "plume"), ("monochrome", "plume-monochrome")):
        svg = adaptive_svg(name)
        outputs[android / f"ic_launcher_{role}.png"] = launcher_png(svg, 432)
    # The Apple system mask needs an edge-to-edge tile.
    square = xml.tostring(tiled("plume", 1024, 0), encoding="unicode")
    for suffix, size in (("60x60@2x", 120), ("60x60@3x", 180),
                         ("76x76@2x~ipad", 152), ("83.5x83.5@2x~ipad", 167)):
        outputs[ios / f"AppIcon{suffix}.png"] = launcher_png(square, size, opaque=True)
    return outputs


def ico(name, draw=png):
    # All entries are PNG with straight alpha. A zero in the header
    # represents 256 pixels. Keep the directory sorted for other hosts.
    directory = struct.pack("<HHH", 0, 1, len(SIZES))
    images = bytearray()
    base = 6 + len(SIZES) * 16
    for size in SIZES:
        image = draw(name, size)
        directory += struct.pack(
            "<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32,
            len(image), base + len(images)
        )
        images.extend(image)
    return directory + images


def main():
    outputs = {
        ("sue_icon" if name == "plume" else name) + ".ico": ico(name)
        for name in ART
    }
    outputs.update({f"{name}-logo.ico": ico(name, logo) for name in ART})
    outputs["sue_icon_512.png"] = png("plume", 512)
    outputs["sue_icon.png"] = png("plume", 1024)
    run = subprocess.run(
        [os.environ.get("FFMPEG", "ffmpeg"), "-loglevel", "error", "-threads",
         "1", "-i", "pipe:0", "-frames:v", "1", "-threads", "1", "-c:v",
         "libjxl", "-distance", "0", "-effort", "4", "-f", "image2pipe", "pipe:1"],
        input=outputs["sue_icon.png"], stdout=subprocess.PIPE, check=True,
    )
    if not run.stdout:
        raise RuntimeError("No JPEG XL data")
    outputs["sue_icon.jxl"] = run.stdout
    files = {FOLDER / name: data for name, data in outputs.items()}
    files.update(package_icons())
    for path, data in files.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        print(path.relative_to(ROOT), len(data))


if __name__ == "__main__":
    main()
