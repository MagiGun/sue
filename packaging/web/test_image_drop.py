"""Optional Chromium check: python test_image_drop.py WEB_DIR SAMPLE_PNG RESULT_DIR"""
import argparse
import base64
import functools
import http.server
import io
import threading
from contextlib import contextmanager
from pathlib import Path

from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright


@contextmanager
def serve(handler):
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/"
        finally:
            server.shutdown()


def fixture(png, deny_read):
    class Source(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path != "/yt3/s88-c-k-c0x00ffffff-no-rj":
                return self.send_error(404)
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(png)))
            if not deny_read:
                self.send_header("Access-Control-Allow-Origin", "*")
            self.end_headers()
            self.wfile.write(png)

    return Source


def site_handler(root, image_url):
    # Chromium suppresses drags between cross-origin siblings. Both documents
    # share Sue's origin, but the PNG itself comes from the second HTTP port.
    body = f"""<!doctype html>
        <style>body {{ margin:0; display:flex }} iframe {{ border:0; height:800px }}</style>
        <iframe width="1280" name="app" src="/"></iframe>
        <iframe width="240" name="source"
          srcdoc='<a href="https://www.youtube.com/@sample"><img width="220" src="{image_url}"></a>'></iframe>""".encode()

    class Site(http.server.SimpleHTTPRequestHandler):
        def do_GET(self):
            if self.path != "/harness":
                return super().do_GET()
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    return functools.partial(Site, directory=str(root.resolve()))


def open_illustration(page):
    """First preset on an empty 1280 by 800 desktop, including the iframe case."""
    page.mouse.click(335, 116, delay=120)


def check(page, site, image_url, out, recovery, sample):
    page.on("pageerror", lambda e: print("Page error:", str(e)[:500]))
    page.on("console", lambda m: print(m.type, m.text[:350]) if m.type == "error" else None)
    page.goto(site + "harness", wait_until="load", timeout=90000)
    app = page.frame(name="app")
    img = page.frame(name="source").locator("img")
    img.evaluate("img => img.decode()")
    img.evaluate("""img => {
        window.events = [];
        for (const type of ["dragstart", "dragend"]) img.addEventListener(type, e => {
            window.events.push({type, types: [...e.dataTransfer.types], effect: e.dataTransfer.dropEffect});
        });
    }""")
    canvas = app.locator("#sue")
    canvas.wait_for()
    app.locator("#loading").wait_for(state="detached", timeout=90000)
    app.evaluate("""() => {
        window.observed = {counts: {}, drops: []};
        for (const type of ["dragenter", "dragover", "drop"]) {
            window.addEventListener(type, e => {
                const {counts, drops} = window.observed;
                counts[type] = (counts[type] || 0) + 1;
                if (type !== "drop") return;
                const dt = e.dataTransfer;
                drops.push({trusted: e.isTrusted, target: e.target.id,
                    types: [...dt.types], files: dt.files.length,
                    url: dt.getData("text/uri-list"), html: dt.getData("text/html").length});
            }, {capture: true, passive: true});
        }
    }""")

    def grab(name, delay):
        page.wait_for_timeout(delay)
        data = page.screenshot(path=out / f"{name}.png",
                               clip=dict(x=0, y=0, width=1280, height=800))
        return Image.open(io.BytesIO(data)).convert("RGB").crop((420, 265, 920, 535))

    page.wait_for_timeout(2200)
    open_illustration(page)
    before = grab("before", 2000)
    assert min(before.getpixel((250, 135))) > 240, "Illustration did not open"
    img.hover()
    page.mouse.down()
    page.mouse.move(1310, 50, steps=6)
    page.mouse.move(656, 402, steps=16)
    page.mouse.move(656, 402)
    page.mouse.up()
    if recovery:
        app.locator("#choose-drop").wait_for(timeout=8000)
        grab("blocked", 100)
        if app.evaluate("window.observed.drops.length") != 1:
            raise AssertionError("Blocked URL unexpectedly generated a file")
        if recovery == "paste":
            app.evaluate("""data => {
                window.fallbackReads = 0;
                Object.defineProperty(navigator, "clipboard", {value: {
                    readText: async () => { window.fallbackReads++; return ""; }
                }});
                window.dispatchEvent(new KeyboardEvent("keydown", {key:"v", ctrlKey:true, bubbles:true}));
                const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
                const dt = new DataTransfer();
                dt.items.add(new File([bytes], "Clipboard", {type:"image/png"}));
                dt.setData("text/plain", "https://art.invalid/source");
                document.dispatchEvent(new ClipboardEvent("paste", {
                    clipboardData:dt, cancelable:true, bubbles:true
                }));
            }""", base64.b64encode(sample.read_bytes()).decode("ascii"))
        else:
            with page.expect_file_chooser() as chooser:
                app.locator("#choose-drop").click()
            chooser.value.set_files(sample)
        app.locator("#drop-note").wait_for(state="hidden", timeout=8000)
    placed = grab("placed", 2300)
    if recovery == "paste" and app.evaluate("window.fallbackReads") != 0:
        raise AssertionError("Image paste also requested the system clipboard text")
    observed = app.evaluate("window.observed")
    print("Source:", img.evaluate("img => window.events"))
    print("Events:", observed)
    canvas.focus()
    page.keyboard.press("Enter")
    after = grab("after", 1700)
    page.keyboard.press("Control+z")
    undo = grab("undo", 1700)

    def delta(image):
        return sum(ImageChops.difference(before, image).convert("L").tobytes())

    preview, committed, restored = map(delta, (placed, after, undo))
    print(f"Delta from before: placed={preview} after={committed} undo={restored}")
    if not any(d["trusted"] and d["target"] == "sue" and d["files"] == 0 and
               (d["url"] == image_url or d["html"]) for d in observed["drops"]):
        raise AssertionError("Expected a trusted URL/HTML drop on #sue without files")
    if [d["files"] for d in observed["drops"]] != [0, 1]:
        raise AssertionError("Expected one file for the single linked image")
    if min(preview, committed) <= 1_000_000:
        raise AssertionError("Image did not visibly change the canvas through Enter")
    if restored >= committed * 0.05:
        raise AssertionError("Ctrl+Z did not restore the original canvas")


def bridge_cases(browser, root):
    """Check names and bytes separately from Rust's format decoders."""
    page = browser.new_page(viewport={"width": 390, "height": 844})
    page.set_content((root / "index.html").read_text(encoding="utf-8").split("<script")[0])
    page.evaluate("document.querySelector('#loading').remove()")
    page.route("**/*", lambda route: route.abort())
    page.add_script_tag(path=root / "image-drop.js")
    results = page.evaluate(r"""async () => {
        const canvas = document.querySelector("#sue");
        const handoffs = [];
        const starts = [];
        const cancelled = [];
        document.addEventListener("sue-drop-start", e => starts.push([e.detail, e.clientX, e.clientY]));
        document.addEventListener("sue-drop-cancel", e => cancelled.push(e.detail));
        document.addEventListener("drop", e => {
            const files = Array.from(e.dataTransfer.files);
            handoffs.push({ticket:e.detail, names:files.map(f => f.name), x:e.clientX, y:e.clientY, files});
        });
        let fetched;
        let mime;
        const bytes = "file contents";
        window.fetch = async (url, options) => {
            if (options.credentials !== "omit" || options.referrerPolicy !== "no-referrer") {
                throw new Error("Unexpected download options");
            }
            fetched = String(url);
            if (url.protocol === "data:") {
                return new Response(decodeURIComponent(fetched.split(",")[1]), {
                    headers: {"Content-Type":"image/svg+xml"}
                });
            }
            return new Response(bytes, {headers: {"Content-Type":mime}});
        };
        async function drop(data) {
            const at = handoffs.length;
            canvas.dispatchEvent(new DragEvent("drop", {
                clientX:215, clientY:493, dataTransfer:data, bubbles:true, cancelable:true
            }));
            for (let i = 0; i < 100 && handoffs.length === at; ++i) {
                await new Promise(resolve => setTimeout(resolve, 10));
            }
            const result = handoffs[at];
            if (handoffs.length !== at + 1 || result.x !== 215 || result.y !== 493) {
                throw new Error("Expected one batch at the pointer");
            }
            return result;
        }
        const extensions = "clip psd psb png jpg jpeg jxl webp tif tiff exr bmp gif tga qoi ico ppm pgm pbm pnm pam suebrush suepack sut abr gbr gih wav flac mp3 ogg aif aiff m4a glb gltf vrm fbx obj svg avi apng cmc sue sueactions".split(" ");
        for (const ext of extensions) {
            const name = "drawing." + ext;
            const data = new DataTransfer();
            const url = "https://art.invalid/" + name + "?v=2";
            data.setData("text/uri-list", "# File\r\n" + url);
            mime = "application/octet-stream";
            const result = await drop(data);
            if (fetched !== url || result.names.join() !== name || await result.files[0].text() !== bytes) {
                throw new Error("Changed file " + name);
            }
        }
        const files = new DataTransfer();
        files.items.add(new File([bytes], "unnamed", {type:"image/webp"}));
        files.items.add(new File([bytes], "second.psb"));
        files.setData("text/html", '<img src="https://art.invalid/duplicate">');
        fetched = null;
        if ((await drop(files)).names.join() !== "unnamed.webp,second.psb" || fetched) {
            throw new Error("File order or duplicate import");
        }
        const svg = new DataTransfer();
        svg.setData("text/html", '<a href="https://art.invalid/channel"><svg viewBox="0 0 16 16" width="16" height="16"><circle cx="8" cy="8" r="6"/></svg></a>');
        const icon = (await drop(svg)).files[0];
        if (icon.type !== "image/png" || !(await icon.arrayBuffer()).byteLength) throw new Error("Missing icon");
        // Keep both downloads alive. Complete them in reverse order, using
        // the same filename with different bytes and release coordinates.
        const pending = [];
        window.fetch = (url, options) => new Promise(resolve => pending.push({resolve, options}));
        const previous = handoffs.length;
        const tickets = [];
        for (const x of [125, 252]) {
            const data = new DataTransfer();
            data.setData("text/uri-list", "https://art.invalid/drawing.png");
            canvas.dispatchEvent(new DragEvent("drop", {
                clientX:x, clientY:400, dataTransfer:data, bubbles:true, cancelable:true
            }));
            const [ticket, left, top] = starts.at(-1);
            if (!ticket || left !== x || top !== 400) throw new Error("Missing release marker");
            tickets.push(ticket);
        }
        if (tickets[0] === tickets[1] || pending.length !== 2 || pending[0].options.signal.aborted) {
            throw new Error("One download superseded the other");
        }
        for (const index of [1, 0]) {
            const n = handoffs.length;
            pending[index].resolve(new Response(String(index), {headers:{"Content-Type":"image/png"}}));
            for (let i = 0; i < 100 && handoffs.length === n; ++i) {
                await new Promise(resolve => setTimeout(resolve, 10));
            }
            const file = handoffs[n];
            if (file?.ticket !== tickets[index] || file.names.join() !== "drawing.png" ||
                await file.files[0].text() !== String(index)) throw new Error("Misdirected batch");
        }
        if (handoffs.length !== previous + 2) throw new Error("Duplicate batch");
        const blocked = new DataTransfer();
        blocked.setData("text/plain", "file:///unavailable");
        fetched = null;
        canvas.dispatchEvent(new DragEvent("drop", {dataTransfer:blocked, bubbles:true, cancelable:true}));
        const box = document.querySelector("#choose-drop").getBoundingClientRect();
        if (fetched || box.width <= 0 || box.left < 0 || box.right > innerWidth || box.bottom > innerHeight) {
            throw new Error("Blocked URL recovery at phone width");
        }
        document.getElementById("dismiss-drop").click();
        if (cancelled.at(-1) !== starts.at(-1)[0]) throw new Error("Dismissal left a stale ticket");
        return extensions.length;
    }""")
    page.close()
    print(f"Preserved {results} named file types, mixed files, inline icon and phone recovery")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("web", type=Path)
    parser.add_argument("sample", type=Path)
    parser.add_argument("results", type=Path)
    parser.add_argument("--recover", choices=["paste", "choose"],
                        help="Block the cross-origin read and check recovery at the drop point")
    parser.add_argument("--bridge-only", action="store_true",
                        help="Check handoff types and phone UI without starting the WASM editor")
    args = parser.parse_args()
    if not (args.web / "sue_bg.wasm").is_file():
        parser.error("WEB_DIR must contain sue_bg.wasm")
    args.results.mkdir(exist_ok=True, parents=True)
    with (serve(fixture(args.sample.read_bytes(), bool(args.recover))) as source,
          serve(site_handler(args.web, source + "yt3/s88-c-k-c0x00ffffff-no-rj")) as site,
          sync_playwright() as p):
        browser = p.chromium.launch(headless=True, args=[
            "--enable-unsafe-swiftshader", "--renderer-process-limit=2",
            "--disable-background-networking", "--disable-extensions",
        ])
        try:
            if args.bridge_only:
                bridge_cases(browser, args.web)
                return
            context = browser.new_context(viewport={"width": 1520, "height": 800}, service_workers="block")
            context.route("**/*", lambda r: r.continue_() if r.request.url.startswith((site, source))
                          else r.abort())
            check(context.new_page(), site, source + "yt3/s88-c-k-c0x00ffffff-no-rj", args.results,
                  args.recover, args.sample)
        finally:
            browser.close()


if __name__ == "__main__":
    main()
