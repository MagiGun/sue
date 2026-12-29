"""Check Sue Web's phone and tablet sizes when the first resize arrives late.

Run python packaging/web/test_touch_layout.py WEB_DIR. Uses the same
local server, Playwright Chromium and Pillow as test_canvas_input.py.
"""
import argparse
import functools
import io
from http.server import SimpleHTTPRequestHandler
from pathlib import Path

from PIL import Image, ImageChops, ImageStat
from playwright.sync_api import sync_playwright
from test_image_drop import serve


def header_height(tab, top=0):
    # The separator is the dark line across the entire default START
    # header. Measure in CSS pixels to compare different pixel densities.
    image = Image.open(io.BytesIO(tab.screenshot(scale="css"))).convert("L")
    strip = image.crop((0, top, image.width, top + 65))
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


def visit_tabs(tab, width, height):
    """Use the actual canvas hit areas. The centered tablet row has a maximum width."""
    def body():
        pixels = Image.open(io.BytesIO(tab.screenshot(scale="css"))).convert("RGB")
        return pixels.crop((0, 60, width, height - 78))

    def tap(index):
        span = min(width - 7, 720)
        tab.touchscreen.tap(round(width / 2 + (index - 2) * span / 5), height - 34)
        tab.wait_for_timeout(620)

    def delta(left, right):
        return sum(ImageStat.Stat(ImageChops.difference(left, right)).mean)

    home = body()
    tap(1)  # Projects
    projects = body()
    assert delta(home, projects) > 8, "Projects did not replace the canvas presets"
    tap(4)  # More
    assert delta(body(), projects) > 3, "More did not replace Projects"
    tap(0)  # Home
    assert delta(home, body()) < 1, "Returning Home changed the launcher"


def visit_safe_edges(tab, width, height, target):
    """Simulate a cutout and home indicator without moving the canvas origin."""
    def inset(top, right, bottom, left):
        tab.evaluate("""values => {
            const root = document.documentElement;
            for (const [key, n] of Object.entries(values))
                root.style.setProperty("--sue-" + key, n + "px");
            window.dispatchEvent(new Event("orientationchange"));
        }""", {"top": top, "right": right, "bottom": bottom, "left": left})
        tab.wait_for_timeout(680)

    def pixels():
        return Image.open(io.BytesIO(tab.screenshot(scale="css"))).convert("L")

    inset(35, 8, 34, 24)
    surface(tab, width, height)
    frame = pixels()
    assert abs(header_height(tab, 35) - target) <= 1
    # Draw is the only light button in this scan line above the label.
    y = height - 34 - 54
    draw = [x for x in range(width) if frame.getpixel((x, y)) >= 175]
    assert draw and abs((draw[0] + draw[-1] + 1) / 2 - (width + 24 - 8) / 2) < 2
    assert max(frame.crop((0, height - 32, width, height)).getextrema()) < 140
    # Projects hit testing is in the original page coordinates.
    def tap(index):
        span = width - 24 - 8 - 7
        tab.touchscreen.tap(round(24 + (width - 32) / 2 + (index - 2) * span / 5),
                            height - 34 - 48)
        tab.wait_for_timeout(660)
    tap(1)
    assert ImageStat.Stat(ImageChops.difference(frame, pixels())).mean[0] > 4
    tap(0)
    assert ImageStat.Stat(ImageChops.difference(frame, pixels())).mean[0] < 1
    inset(0, 0, 0, 0)
    assert abs(header_height(tab) - target) <= 1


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
            if density == 1.5:
                visit_tabs(tab, width, height)
                if width == 390:
                    visit_safe_edges(tab, width, height, target)
            # A fresh Home has only canvas choices. Exclude the app icon
            # and navigation from this check for a sample illustration.
            frame = Image.open(io.BytesIO(tab.screenshot(scale="css"))).convert("RGB")
            body = frame.crop((0, 60, width, height - 78)).convert("HSV")
            vivid = sum(body.getchannel("S").histogram()[96:])
            assert vivid < body.width * body.height * 0.01, "unexpected artwork on Home"
            # Illustration belongs in the first row, just below Custom.
            tab.touchscreen.tap({390: 102, 768: 108, 1024: 145}[width], observed + 108)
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
