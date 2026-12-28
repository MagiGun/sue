"""Build the shipped app icons from the editable SVGs. Run from the source tree.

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
SIZES = (16, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256)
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
    if root.get("viewBox") != "0 0 576 576":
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


def png(name, size):
    src = source(name, size <= 32)
    data = resvg_py.svg_to_bytes(
        svg_path=str(src), width=size, height=size, skip_system_fonts=True
    )
    if struct.unpack(">II", data[16:24]) != (size, size):
        raise ValueError(f"Wrong dimensions for {src} at {size}")
    return data


def launcher_svg(name, adaptive):
    # Work on vector elements before rendering. The Apple system mask
    # needs an edge-to-edge tile. Android supplies its own background.
    root = xml.parse(source(name, False)).getroot()
    tile = root.find(f"{{{SVG}}}rect[@id='tile']")
    if adaptive:
        if tile is not None:
            root.remove(tile)
        # Centre the 576-unit design in a 108dp layer. Its most distant
        # tip sits just inside the 66dp diameter safe circle at every dpi.
        root.set("viewBox", "-180 -180 936 936")
    else:
        if tile is None:
            raise ValueError("The opaque launcher needs a background tile")
        tile.attrib.pop("rx", None)
        tile.attrib.pop("ry", None)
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
    outputs = {FOLDER / f"sue_icon_{size}.png": png("plume", size)
               for size in (16, 32)}
    for role, name in (("foreground", "plume"), ("monochrome", "plume-monochrome")):
        svg = launcher_svg(name, adaptive=True)
        outputs[android / f"ic_launcher_{role}.png"] = launcher_png(svg, 432)
    square = launcher_svg("plume", adaptive=False)
    for suffix, size in (("60x60@2x", 120), ("60x60@3x", 180),
                         ("76x76@2x~ipad", 152), ("83.5x83.5@2x~ipad", 167)):
        outputs[ios / f"AppIcon{suffix}.png"] = launcher_png(square, size, opaque=True)
    return outputs


def ico(name):
    # All entries are PNG with straight alpha. A zero in the header
    # represents 256 pixels. Keep the directory sorted for other hosts.
    directory = struct.pack("<HHH", 0, 1, len(SIZES))
    images = bytearray()
    base = 6 + len(SIZES) * 16
    for size in SIZES:
        image = png(name, size)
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
