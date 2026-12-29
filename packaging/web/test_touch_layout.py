"""Check Sue Web's phone and tablet sizes when the first resize arrives late.

Run python packaging/web/test_touch_layout.py WEB_DIR. Uses the same
local server, Playwright Chromium and Pillow as test_canvas_input.py.
"""
import argparse
import functools
import io
from http.server import SimpleHTTPRequestHandler
from pathlib import Path

from PIL import Image, ImageStat
from playwright.sync_api import sync_playwright
from test_image_drop import serve


def header_height(tab):
    # The separator is the dark line across the entire default START
    # header. Measure in CSS pixels to compare different pixel densities.
    image = Image.open(io.BytesIO(tab.screenshot(scale="css"))).convert("L")
    strip = image.crop((0, 0, image.width, 65))
    def brightness(y):
        return ImageStat.Stat(strip.crop((0, y, strip.width, y + 1))).median[0]
    line = min(range(25, 60), key=brightness)
    assert brightness(line) + 6 < brightness(line - 2), "missing START header"
    return line + 1


def surface(tab, width, height):
    # winit can report a CSS-sized backing store on a high-density
    # page. Both the swap chain and pointer mapping use device pixels.
    tab.wait_for_function("""([width, height]) => {
        const c = document.getElementById("sue");
        return c.clientWidth === width && c.clientHeight === height
            && Math.abs(c.width - width * devicePixelRatio) <= 1
            && Math.abs(c.height - height * devicePixelRatio) <= 1;
    }""", arg=[width, height], timeout=20000)


def check(browser, base, width, height, density, late, target):
    tab = browser.new_page(
        viewport={"width": width, "height": height}, device_scale_factor=density, locale="en-US",
        is_mobile=True, has_touch=True, user_agent="Mozilla/5.0 (Linux; Android 14) Chrome/135",
    )
    try:
        errors = []
        tab.on("pageerror", lambda exc: errors.append(str(exc)[:300]))
        tab.route("**/*", lambda r: r.continue_() if r.request.url.startswith(base) else r.abort())
        if late:
            # Change callback timing only. The canvas and browser still
            # report their actual sizes and the ordinary events still run.
            tab.add_init_script("""window.ResizeObserver = class extends ResizeObserver {
                constructor(callback) {
                    super((entries, observer) => {
                        if (entries.some(entry => entry.target.id === "sue")) {
                            window.sueResizePending = true;
                            setTimeout(() => {
                                callback(entries, observer);
                                window.sueResizeDelivered = true;
                            }, 1700);
                        } else callback(entries, observer);
                    });
                }
            };""")
        tab.goto(base, wait_until="domcontentloaded")
        tab.locator("#loading").wait_for(state="detached", timeout=120000)
        if late:
            tab.wait_for_function("window.sueResizeDelivered === true", timeout=15000)
        tab.wait_for_timeout(1600)
        surface(tab, width, height)
        observed = header_height(tab)
        print(width, height, density, "deferred" if late else "ordinary", observed, flush=True)
        assert abs(observed - target) <= 1, (observed, target)
        if density > 1:
            tab.set_viewport_size(dict(width=height, height=width))
            surface(tab, height, width)
            tab.set_viewport_size(dict(width=width, height=height))
            surface(tab, width, height)
            tab.wait_for_timeout(650)
            assert abs(header_height(tab) - target) <= 1
            # Tap Illustration at its visible position after the round trip.
            x, y = {390: (125, 359), 768: (302, 305), 1024: (309, 345)}[width]
            tab.touchscreen.tap(x, y)
            tab.wait_for_timeout(1650)
            raw = tab.screenshot(scale="css")
            cx, cy = width // 2, height // 2
            paper = Image.open(io.BytesIO(raw)).convert("L")
            center = paper.crop((cx - 35, cy - 35, cx + 35, cy + 35))
            assert ImageStat.Stat(center).median[0] > 240, "Illustration did not open"
        assert not errors, errors
    finally:
        tab.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("web", type=Path)
    root = parser.parse_args().web.resolve()
    assert (root / "sue_bg.wasm").is_file()
    with serve(functools.partial(SimpleHTTPRequestHandler, directory=str(root))) as base:
        with sync_playwright() as pw:
            browser = pw.chromium.launch(headless=True, args=[
                "--enable-unsafe-swiftshader", "--renderer-process-limit=1",
                "--disable-background-networking", "--disable-component-update",
                "--no-proxy-server", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            ])
            try:
                for width, height, density, late, points in (
                    (1024, 768, 1, True, 44),
                    (1024, 768, 1, False, 44),
                    (768, 1024, 1.5, True, 44),
                    (390, 844, 1.5, True, 52),
                    (390, 844, 2.625, False, 52),
                    (1024, 768, 1.25, False, 44),
                ):
                    check(browser, base, width, height, density, late, round(points * 0.9))
            finally:
                browser.close()


if __name__ == "__main__":
    main()
