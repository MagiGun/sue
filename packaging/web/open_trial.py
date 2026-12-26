"""Run a local trial beside an exported Sue site, on loopback only."""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import socket
import webbrowser


class TrialServer(ThreadingHTTPServer):
    # The general HTTP server's reuse flag allows two Windows servers
    # to bind the same port and handle each other's requests.
    allow_reuse_address = not hasattr(socket, "SO_EXCLUSIVEADDRUSE")
    allow_reuse_port = False

    def server_bind(self):
        if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
            self.socket.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        super().server_bind()


def serve(site):
    """Keep the same browser origin on restart so IndexedDB stays reachable."""
    if not (site / "sue_bg.wasm").is_file():
        raise FileNotFoundError("Missing site/sue_bg.wasm. Extract the entire trial first.")
    handler = partial(SimpleHTTPRequestHandler, directory=str(site))
    record = site.parent / ".trial-port"
    port = 0
    try:
        saved = int(record.read_text(encoding="ascii").strip())
        if 1024 <= saved <= 65535:
            port = saved
    except (OSError, ValueError):
        pass
    try:
        server = TrialServer(("127.0.0.1", port), handler)
    except OSError:
        if not port:
            raise
        # Never direct a browser to another process on the preferred port.
        # A second test session must not replace the remembered origin.
        print("The trial address is busy. This window has separate browser storage.")
        return TrialServer(("127.0.0.1", 0), handler)
    if not port:
        try:
            record.write_text(str(server.server_port), encoding="ascii")
        except OSError:
            print("This folder is read-only. The trial address may change next time.")
    return server


def main():
    site = Path(__file__).resolve().parent / "site"
    with serve(site) as server:
        url = f"http://127.0.0.1:{server.server_port}/"
        print(f"Opening {url}\nSave a local copy before closing. Press Ctrl+C here to stop.")
        webbrowser.open(url)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
