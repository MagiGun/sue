"""Headless browser check of pen packets and the unsaved-work guard.

Run python packaging/web/test_canvas_input.py WEB_DIR with the same
Chromium setup as test_image_drop.py. Serve only a local trial.
"""
import argparse
import functools
import io
from http.server import SimpleHTTPRequestHandler
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright
from test_image_drop import open_illustration, serve


def check(tab, base):
    errors = []
    tab.on("pageerror", lambda exc: errors.append(str(exc)[:400]))
    tab.route("**/*", lambda r: r.continue_() if r.request.url.startswith(base) else r.abort())
    tab.goto(base, wait_until="domcontentloaded")
    tab.locator("#loading").wait_for(state="detached", timeout=120000)
    tab.wait_for_timeout(2000)
    open_illustration(tab)
    tab.wait_for_timeout(1800)
    canvas = tab.locator("#sue")
    guard = "!window.dispatchEvent(new Event('beforeunload', {cancelable:true}))"
    assert not tab.evaluate(guard), "a new blank drawing must not block navigation"
    # The browser may give focus to the canvas before the GPU is ready.
    # Don't force a focus change here. The first stroke must actually
    # land even if there hasn't been a single focus event since startup.
    def ink(y):
        area = dict(x=550, y=y - 8, width=100, height=16)
        shot = Image.open(io.BytesIO(tab.screenshot(clip=area))).convert("L")
        return sum(1 for value in shot.tobytes() if value < 160)

    assert ink(450) == 0
    tab.mouse.move(510, 450)
    tab.mouse.down()
    tab.mouse.move(690, 450, steps=18)
    tab.mouse.up()
    tab.wait_for_function(guard, timeout=15000)
    tab.wait_for_timeout(600)
    first = ink(450)
    assert first >= 100, "no visible line after first drag"

    # Compare the real pixels as well as the leave prompt. Move the brush
    # cursor away before comparing the image returned by history.
    tab.mouse.move(425, 380)
    tab.keyboard.press("Control+z")
    tab.wait_for_function(f"() => !({guard})", timeout=12000)
    assert ink(450) == 0, "Undo must return to a clean blank drawing"
    tab.keyboard.press("Control+Shift+z")
    tab.wait_for_function(guard, timeout=12000)
    tab.wait_for_timeout(650)
    assert ink(450) == first, "Redo must restore the first stroke"
    assert tab.evaluate(guard), "Leaving a redone stroke must still ask"
    print("Clean undo and protected redo", first, flush=True)

    session = tab.context.new_cdp_session(tab)
    def finger(phase, x=470):
        points = [] if phase == "touchEnd" else [dict(x=x, y=540, id=19, force=0.4)]
        session.send("Input.dispatchTouchEvent", dict(type=phase, touchPoints=points))
        tab.wait_for_timeout(110)

    def pen_line(y, lift_palm=False, force=0.72):
        for kind, x in [
            ("mouseMoved", 490), ("mousePressed", 490),
            ("mouseMoved", 550), ("mouseMoved", 600),
            ("mouseMoved", 650), ("mouseMoved", 690), ("mouseReleased", 690),
        ]:
            down = kind == "mousePressed" or (kind == "mouseMoved" and x > 490)
            session.send("Input.dispatchMouseEvent", dict(
                type=kind, x=x, y=y, button="none" if kind == "mouseMoved" else "left",
                buttons=1 if down else 0, pointerType="pen", force=force if down else 0,
                clickCount=0 if kind == "mouseMoved" else 1,
            ))
            if lift_palm and x == 550:
                finger("touchEnd")
            tab.wait_for_timeout(90)
        tab.wait_for_timeout(700)
        return ink(y)

    assert pen_line(340) >= 80, "no visible pen stroke"
    # A stroke that begins while a finger is resting on the canvas must
    # replace its provisional mark and survive the finger's late lift.
    finger("touchStart")
    finger("touchMove", 580)
    stylus = pen_line(230, lift_palm=True)
    palm = ink(540)
    print(f"Dark pixels in test areas, palm {palm}, stylus {stylus}")
    assert palm == 0 and stylus >= 80, "a palm interfered with the stylus"
    # Send each batch as a real DOM event, with a simulated digitizer.
    # Record accesses to tiltX, which winit's cursor route doesn't read.
    canvas.evaluate("""canvas => {
        window.samples = [];
        window.sendPen = (kind, x, entries) => {
            const pointer = (x, tag) => {
                const down = kind !== "pointerup";
                const pen = new PointerEvent(kind, {
                    pointerId: 7, pointerType: "pen", isPrimary: true,
                    clientX: x, clientY: 400, buttons: down ? 1 : 0,
                    pressure: down ? 0.64 : 0, button: kind === "pointermove" ? -1 : 0,
                    bubbles: true, cancelable: true
                });
                Object.defineProperty(pen, "tiltX", {get() {samples.push(tag);return 18}});
                return pen;
            };
            const parts = entries.map(p => pointer(p, p));
            const pen = pointer(x, kind);
            if (kind === "pointermove") {
                Object.defineProperty(pen, "getCoalescedEvents", {value: () => parts});
            }
            canvas.dispatchEvent(pen);
        };
    }""")
    for kind, x, batch in [
        ("pointerdown", 510, []),
        ("pointermove", 620, [540, 590, 620]),
        ("pointermove", 680, []),
        ("pointerup", 680, []),
    ]:
        tab.evaluate("args => sendPen(...args)", [kind, x, batch])
        tab.wait_for_timeout(120)
    reads = tab.evaluate("samples")
    assert reads == ["pointerdown", 540, 590, 620, "pointermove", "pointerup"], reads
    paced_light = pen_line(312, force=0.39)
    paced_heavy = pen_line(373, force=1)
    assert 60 <= paced_light < paced_heavy, "the device ignored pressure"

    # With identical landing positions and device timestamps, compare
    # separate contacts and two press/release pairs in one browser task.
    # Comparing differently sampled curves can measure speed taper or the
    # subpixel phase of the fitted canvas instead of pressure.
    def masks():
        raw = tab.screenshot(clip=dict(x=550, y=278, width=100, height=225))
        image = Image.open(io.BytesIO(raw)).convert("L")
        return tuple(
            bytes(value < 160 for value in image.crop((0, y, 100, y + 16)).tobytes())
            for y in (0, 209)
        )

    def send(indices, quick=False):
        canvas.evaluate("""(canvas, {indices, quick}) => {
            const gap = quick ? 0.1 : 2;
            const points = quick ? [550,600,650,690]
                : Array.from({length:21}, (_,i) => 510 + 10*i);
            const start = quick ? 490 : 500;
            let time = performance.now() - (points.length+3)*indices.length*gap;
            for (const i of indices) {
                const [y, pressure] = [[286,0.39],[495,1]][i];
                const send = (kind, x, buttons) => {
                    const event = new PointerEvent(kind, {
                        pointerId: 9, pointerType: "pen", isPrimary: true,
                        clientX: x, clientY: y, buttons,
                        pressure: buttons ? pressure : 0,
                        button: kind === "pointermove" ? -1 : 0,
                        bubbles: true, cancelable: true
                    });
                    time += gap;
                    Object.defineProperty(event, "timeStamp", {value:time});
                    canvas.dispatchEvent(event);
                };
                send("pointermove", start, 0);
                send("pointerdown", start, 1);
                for (const x of points) send("pointermove", x, 1);
                send("pointerup", points.at(-1), 0);
            }
        }""", dict(indices=indices, quick=quick))
        tab.wait_for_timeout(1250)

    def undo():
        tab.keyboard.press("Control+z")
        tab.wait_for_timeout(850)

    blank = masks()
    assert not any(map(sum, blank))
    send([0])
    send([1])
    separate = masks()
    assert 60 <= sum(separate[0]) < sum(separate[1])
    undo()
    assert masks() == (separate[0], blank[1]), "separate contacts merged"
    undo()
    assert masks() == blank
    send([0, 1])
    together = masks()
    print("Light and heavy contacts, separate", tuple(map(sum, separate)),
          "together", tuple(map(sum, together)))
    assert together == separate, "pressure changed inside a batch"
    undo()
    assert masks() == (together[0], blank[1]), "lift merged the two contacts"
    tab.keyboard.press("Control+Shift+z")
    tab.wait_for_timeout(850)
    assert masks() == together, "redo changed the second contact"
    undo()
    undo()
    assert masks() == blank

    # Four packet moves, delivered less than a millisecond after landing.
    # A confirmed firm press must not stay at the initial spike guard.
    send([0, 1], quick=True)
    light, heavy = map(sum, masks())
    print("Fast short contacts", light, heavy)
    assert light >= 60 and heavy > 1.25 * light, "a fast stroke lost its pressure"
    assert not errors, errors
    print("Verified first drag and pen pixels, coalesced pen readings, empty-batch fallback and unsaved navigation guard")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("web", type=Path)
    root = parser.parse_args().web.resolve()
    assert (root / "sue_bg.wasm").is_file()
    with serve(functools.partial(SimpleHTTPRequestHandler, directory=str(root))) as base:
        with sync_playwright() as pw:
            browser = pw.chromium.launch(headless=True, args=[
                "--enable-unsafe-swiftshader", "--renderer-process-limit=2",
                "--disable-background-networking",
            ])
            try:
                check(browser.new_page(viewport={"width": 1280, "height": 800}), base)
            finally:
                browser.close()


if __name__ == "__main__":
    main()
