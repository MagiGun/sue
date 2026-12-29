"""Check touch text entry and ordinary desktop keys in Sue's New dialog.

Run python packaging/web/test_touch_ime.py WEB_DIR with Playwright Chromium.
Native keyboard visibility still needs a device check.
"""
import argparse
import functools
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright


def copied_text(tab, expected):
    # Ask the real egui field. Its contents never belong in the DOM proxy.
    start = tab.evaluate("imeCheck.copies.length")
    tab.keyboard.press("Control+a")
    tab.wait_for_timeout(150)
    tab.keyboard.press("Control+c")
    tab.wait_for_function("n => imeCheck.copies.length > n", arg=start, timeout=8000)
    actual = tab.evaluate("n => imeCheck.copies.slice(n)", start)
    assert actual == [expected], (expected, actual)


def canvas_again(tab):
    tab.wait_for_function("""() => document.activeElement.id === "sue"
        && !document.getElementById("sue-ime")""", timeout=8000)


def touch_name(tab):
    assert tab.locator("#sue-ime").count() == 0
    tab.evaluate("imeCheck.touch = false")
    tab.touchscreen.tap(265, 295)
    assert tab.evaluate("imeCheck.touch"), "expected trusted primary touch on #sue"
    tab.wait_for_function("document.activeElement.id === 'sue-ime'", timeout=8000)
    proxy = tab.locator("#sue-ime")
    assert proxy.evaluate("""el => el instanceof HTMLTextAreaElement
        && el.parentNode === document.body && el.tabIndex < 0 && el.value.length <= 2""")
    return proxy


def phone(tab):
    tab.touchscreen.tap(331, 304)  # + Custom in a fresh English START page
    tab.wait_for_timeout(1800)
    # Changing from one numeric field to another must commit to the
    # right field without leaking text or losing keyboard focus.
    for y, value in ((389, "1688"), (433, "1244")):
        tab.touchscreen.tap(191, y)
        tab.wait_for_timeout(480)
        tab.wait_for_function("document.activeElement.id === 'sue-ime'", timeout=8000)
        tab.keyboard.press("Control+a")
        tab.keyboard.insert_text(value)
        copied_text(tab, value)
    tab.touchscreen.tap(90, 612)
    canvas_again(tab)
    tab.wait_for_timeout(440)
    proxy = touch_name(tab)
    tab.keyboard.press("Control+a")
    tab.wait_for_timeout(150)
    tab.keyboard.insert_text("Ink!")
    assert proxy.evaluate("el => el.value.length <= 2"), "retained committed text"
    tab.keyboard.press("Backspace")
    proxy.evaluate("""el => {
        const compose = (kind, data) => el.dispatchEvent(
            new CompositionEvent(kind, {bubbles:true, data}));
        compose("compositionstart", "");
        compose("compositionupdate", "に");
        el.dispatchEvent(new InputEvent("input", {bubbles:true, isComposing:true,
            inputType:"insertCompositionText", data:"に"}));
    }""")
    tab.wait_for_timeout(160)  # Let the preedit reach the canvas before commit.
    proxy.evaluate("""el => {
        el.dispatchEvent(new CompositionEvent("compositionend", {bubbles:true, data:"虹"}));
        // Some keyboards follow compositionend with a second input notification.
        el.dispatchEvent(new InputEvent("input", {bubbles:true,
            inputType:"insertFromComposition", data:"虹"}));
        const data = new DataTransfer();
        data.setData("text/plain", "-12");
        el.dispatchEvent(new ClipboardEvent("paste", {
            clipboardData:data, cancelable:true, bubbles:true}));
    }""")
    copied_text(tab, "Ink虹-12")
    assert proxy.evaluate("el => el === document.activeElement && el.value.length <= 2")
    tab.touchscreen.tap(90, 612)  # Blank area inside New, away from all controls.
    canvas_again(tab)
    touch_name(tab)
    copied_text(tab, "Ink虹-12")
    tab.keyboard.press("Enter")
    canvas_again(tab)


def desktop(tab):
    tab.mouse.click(60, 174, delay=100)  # New
    tab.wait_for_timeout(1800)
    tab.mouse.click(755, 330, delay=100)  # File name
    tab.wait_for_timeout(250)
    canvas_again(tab)
    tab.keyboard.press("Control+a")
    tab.keyboard.type("ink3", delay=60)
    tab.keyboard.press("Backspace")
    copied_text(tab, "ink")
    assert not tab.evaluate("imeCheck.proxyFocused"), "desktop editor stole canvas focus"
    canvas_again(tab)


def check(browser, base, touch):
    options = dict(viewport=dict(width=1400, height=884), locale="en-US")
    if touch:
        options.update(viewport=dict(width=398, height=863), device_scale_factor=1.5,
                       is_mobile=True, has_touch=True,
                       user_agent="Mozilla/5.0 (Linux; Android 14) Chrome/135")
    tab = browser.new_page(**options)
    errors = []
    tab.on("pageerror", lambda exc: errors.append(str(exc)[:300]))
    tab.route("**/*", lambda r: r.continue_() if r.request.url.startswith(base) else r.abort())
    tab.add_init_script("""{
        const state = window.imeCheck = {copies:[], touch:false, proxyFocused:false};
        Object.defineProperty(navigator.clipboard, "writeText", {
            value: async text => { state.copies.push(text); }
        });
        window.addEventListener("pointerdown", e => {
            state.touch = e.isTrusted && e.isPrimary && e.pointerType === "touch"
                && e.target.id === "sue";
        }, true);
        window.addEventListener("focusin", e => {
            if (e.target.id === "sue-ime") state.proxyFocused = true;
        }, true);
    }""")
    try:
        tab.goto(base, wait_until="domcontentloaded")
        tab.locator("#loading").wait_for(state="detached", timeout=120000)
        tab.wait_for_timeout(1800)
        assert tab.locator("#sue-ime").count() == 0, "idle keyboard proxy"
        (phone if touch else desktop)(tab)
        assert not errors, errors
        print("Phone IME passed" if touch else "Desktop canvas keys passed", flush=True)
    except Exception:
        if not tab.is_closed():
            print("IME check state", ascii(tab.evaluate("""() => ({
                active:document.activeElement?.id, proxy:!!document.getElementById("sue-ime"),
                ...window.imeCheck
            })""")), ascii(errors), flush=True)
        raise
    finally:
        tab.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("web", type=Path)
    root = parser.parse_args().web.resolve()
    assert (root / "sue_bg.wasm").is_file()
    site = functools.partial(SimpleHTTPRequestHandler, directory=str(root))
    with ThreadingHTTPServer(("127.0.0.1", 0), site) as server, sync_playwright() as pw:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{server.server_port}/"
        browser = pw.chromium.launch(headless=True, args=[
            "--enable-unsafe-swiftshader", "--renderer-process-limit=1",
            "--disable-background-networking", "--disable-component-update",
            "--no-proxy-server", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        ])
        try:
            check(browser, base, True)
            check(browser, base, False)
        finally:
            browser.close()
            server.shutdown()


if __name__ == "__main__":
    main()
