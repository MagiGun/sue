"""Build an editable animated postcard in a new folder with only Python and Sue."""

import json
import math
import os
from pathlib import Path
import shutil
import random
import subprocess
import sys

here = Path(__file__).resolve().parent
packaged = here.parent / "bin" / "sue-cli.exe"
exe = (
    sys.argv[1]
    if len(sys.argv) > 1
    else packaged if packaged.is_file() else shutil.which("sue-cli")
)
if not exe:
    raise SystemExit("Usage: python mcp_postcard.py path/to/sue-cli [new-folder]")
out = (Path(sys.argv[2]) if len(sys.argv) > 2 else Path.cwd() / "My postcard").resolve()
out.mkdir(parents=True, exist_ok=True)
if any(out.iterdir()):
    raise SystemExit(
        "Choose a fresh output directory so your previous drawing is preserved."
    )


class Studio:
    def __init__(self):
        self.proc = subprocess.Popen(
            [str(exe), "mcp", "--workspace", str(out), "--cpu"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            env={**os.environ, "SUE_THREADS": "1"},
        )
        self.serial = 0
        self.rpc(
            "initialize",
            {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "postcard", "version": "1"},
            },
        )
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.proc.stdin.write(json.dumps(message) + "\n")
        self.proc.stdin.flush()

    def rpc(self, method, params):
        self.serial += 1
        self.send(
            {"jsonrpc": "2.0", "id": self.serial, "method": method, "params": params}
        )
        response = json.loads(self.proc.stdout.readline())
        if "error" in response:
            raise RuntimeError(response["error"])
        return response["result"]

    def call(self, tool, **args):
        result = self.rpc("tools/call", {"name": "sue_" + tool, "arguments": args})
        text = result["content"][0]["text"]
        if result.get("isError"):
            raise RuntimeError(tool + " " + text)
        return json.loads(text)

    def close(self):
        self.proc.stdin.close()
        if self.proc.wait():
            raise RuntimeError("Sue exited with an error")


def stroke(color, size, *points):
    return {"color": "#" + color, "size": size, "points": points}


def paint(layer, strokes):
    for i in range(0, len(strokes), 40):
        s.call("ink", layer=layer, strokes=strokes[i : i + 40])


def plane(name, z, scale):
    member = s.call("world", action="new_plane", name=name)["member"]
    s.call("world", action="place", member=member, z=z, scale=scale)
    return member


def blend(a, b, t):
    return "".join(
        "%02x" % round(int(a[i : i + 2], 16) * (1 - t) + int(b[i : i + 2], 16) * t)
        for i in (0, 2, 4)
    )


def draw():
    s.call("canvas", action="new", name="Evening Flight", width=640, height=360)
    s.call("canvas", action="timeline", name="Sunset crossing", fps=12, frames=24)
    s.call("world", action="new_camera", name="Harbour shot")
    rng = random.Random(1701)
    sky = plane("Peach light", -1.2, 1.5)
    lines = []
    for y in range(0, 360, 6):
        col = (
            blend("31376b", "f27971", min(y / 185, 1))
            if y < 185
            else blend("f27971", "ffd88a", min((y - 185) / 65, 1))
        )
        lines.append(stroke(col, 15, (0, y), (639, y)))
    for _ in range(33):
        lines.append(
            stroke(
                "ffdec0",
                rng.uniform(1, 2.8),
                (rng.randint(12, 628), rng.randint(7, 105)),
            )
        )
    lines += [stroke("ffdda1", 122, (382, 154)), stroke("fff2b9", 112, (382, 154))]
    for x, y, w in [
        (196, 118, 88),
        (290, 159, 71),
        (404, 145, 76),
        (393, 149, 48),
        (81, 179, 140),
        (429, 92, 90),
        (55, 85, 106),
    ]:
        lines.append(
            stroke("ffb995", 4, (x, y, 0.2), (x + w * 0.6, y - 2, 1), (x + w, y, 0.2))
        )
    paint(sky, lines)
    coast = plane("Distant ridges and sea", -0.35, 1.21)
    ridges = []
    for n, base, color in [(0, 218, "9a5474"), (1, 239, "603f68")]:
        crest = []
        for x in range(0, 640, 4):
            y = (
                base
                + 16 * math.sin(x / 54 + n)
                + 8 * math.sin(x / 17 + n * 4)
                + 4 * math.cos(x / 7)
                + rng.uniform(-2, 2)
            )
            crest.append((x, y))
            ridges.append(stroke(color, 12, (x, y), (x, 280)))
        ridges.append(stroke(color, 12, *[(x, y + 5) for x, y in crest]))
        ridges.append(stroke(color, 8, *crest))
    for y in range(252, 360, 7):
        ridges.append(
            stroke(blend("df7070", "252d57", (y - 252) / 110), 13, (0, y), (639, y))
        )
    for j in range(37):
        y = 254 + j * 2.5
        x = 386 + rng.uniform(-22, 22)
        w = rng.uniform(3, 31) * (1 - j / 55)
        ridges.append(stroke("ffc783", rng.uniform(1, 4), (x - w, y), (x + w, y)))
    paint(coast, ridges)
    land = plane("Wind in the reeds", 0.4, 1.12)
    stems = []
    for _ in range(115):
        x = rng.randint(12, 625)
        h = (42 + 90 * abs(x - 320) / 320) * rng.uniform(0.2, 1)
        stems.append(
            stroke(
                "171f41",
                rng.uniform(3, 9),
                (x, 359),
                (x - 4, 359 - h * 0.55),
                (x + 10, 359 - h, 0.15),
            )
        )
    for x, h in [(23, 110), (67, 91), (92, 95), (523, 103), (561, 98), (615, 124)]:
        stems.append(
            stroke("171f41", 3, (x, 359), (x - 5, 359 - h * 0.53), (x + 12, 354 - h))
        )
        stems.append(stroke("171f41", 7, (x + 7, 363 - h), (x + 16, 344 - h)))
    stems.append(stroke("171f41", 48, (0, 354), (224, 359), (439, 359), (639, 348)))
    paint(land, stems)
    bird = plane("Swallow", 0.65, 0.85)
    folder = s.call("world", action="animate_plane", member=bird)["member"]
    s.call("world", action="facing", member=folder, facing="camera")
    for i in range(12):
        layer = (
            bird
            if i == 0
            else s.call("world", action="new_cel", member=folder, frame=2 * i)["cel"]
        )
        lift = math.cos(i * math.pi / 3)
        y = 142 + 5 * math.sin(i * math.pi / 3)
        marks = [
            stroke(
                "202042",
                15,
                (274, y + 5, 0.2),
                (319, y, 1),
                (343, y - 4, 0.6),
                (356, y - 3, 0.1),
            ),
            stroke("202042", 9, (302, y + 3), (264, y - 10, 0.15)),
            stroke("202042", 9, (302, y + 3), (268, y + 22, 0.12)),
            stroke(
                "202042",
                21,
                (321, y),
                (291, y - lift * 27, 0.74),
                (247, y - lift * 47, 0.08),
            ),
            stroke(
                "332644",
                16,
                (318, y),
                (321, y - lift * 32, 0.67),
                (297, y - lift * 58, 0.13),
            ),
            stroke("fff2af", 3, (311, y + 6, 0.2), (323, y + 5), (334, y + 1, 0.2)),
            stroke("fc8859", 4, (334, y + 1), (341, y - 1, 0.4)),
        ]
        paint(layer, marks)
    for frame, x, pan in [(0, -1.25, -0.14), (23, 1.25, 0.14)]:
        s.call(
            "world",
            action="key_placement",
            member=folder,
            frame=frame,
            x=x,
            ease="linear",
        )
        s.call("world", action="key_camera", frame=frame, pan_x=pan, ease="linear")
    s.call("file", action="save", name="Evening Flight.sue")
    for frame in range(24):
        s.call("preview", frame=frame, name="Flight-%02d.png" % frame)


if __name__ == "__main__":
    s = Studio()
    try:
        draw()
        print(out / "Evening Flight.sue")
    finally:
        s.close()
