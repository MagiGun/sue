// Browser drags often contain only HTML and a URL. Read the strings
// during the drop, then hand the bytes to Sue's ordinary file importer.
(() => {
  "use strict";
  const canvas = document.getElementById("sue");
  const notice = document.getElementById("drop-note");
  const status = document.getElementById("drop-message");
  const close = document.getElementById("dismiss-drop");
  const choose = document.getElementById("choose-drop");
  const local = document.getElementById("local-drop");
  const limit = 128 * 1024 * 1024;
  const types = {
    "image/jpeg": "jpg", "image/png": "png", "image/gif": "gif",
    "image/webp": "webp", "image/bmp": "bmp", "image/tiff": "tif",
    "image/apng": "apng", "image/qoi": "qoi", "image/x-tga": "tga",
    "image/x-icon": "ico", "image/vnd.microsoft.icon": "ico",
    "image/vnd.adobe.photoshop": "psd", "image/jxl": "jxl",
    "audio/wav": "wav", "audio/x-wav": "wav", "audio/mpeg": "mp3",
    "audio/mp4": "m4a", "audio/aiff": "aiff", "audio/x-aiff": "aiff",
    "audio/flac": "flac", "audio/ogg": "ogg", "video/mp4": "mp4",
    "video/webm": "webm", "video/x-msvideo": "avi",
    "model/gltf-binary": "glb", "model/gltf+json": "gltf",
    "application/pdf": "pdf", "text/plain": "txt"
  };
  const prepared = new WeakSet();
  const notices = new Set();
  let serial = 0, showing, choosing;
  // The Rust side captures the visible view now, before the first await.
  // Each synthetic drop carries this ticket even when recovered by hand.
  function signal(type, point) {
    document.dispatchEvent(new DragEvent(type, {
      detail: point.ticket, clientX: point.x, clientY: point.y
    }));
  }
  function begin(x, y) {
    const point = {x, y, ticket: ++serial};
    signal("sue-drop-start", point);
    return point;
  }
  function refresh() {
    showing = Array.from(notices).find(point => point.error) || notices.values().next().value;
    notice.hidden = !showing;
    if (!showing) return;
    choose.hidden = !showing.error;
    status.textContent = showing.error || "Importing dropped file…";
  }
  function dismiss() {
    if (!showing) return;
    showing.cancelled = true;
    showing.job?.abort();
    signal("sue-drop-cancel", showing);
    notices.delete(showing);
    refresh();
  }
  close.addEventListener("click", () => { dismiss(); canvas.focus(); });
  document.addEventListener("keydown", e => {
    if (!notice.hidden && e.key === "Escape") dismiss();
  });
  function message(point, text) {
    point.error = text;
    notices.add(point);
    refresh();
  }
  function source(data) {
    const markup = data.getData("text/html");
    const uris = data.getData("text/uri-list").split(/\r?\n/).filter(s => !s.startsWith("#"));
    const candidates = [];
    let link, image;
    // Template contents stay inert. Never mount markup from a dropped page.
    if (markup && markup.length <= 12 * 1024 * 1024) {
      const template = document.createElement("template");
      template.innerHTML = markup;
      const img = template.content.querySelector("img[src]");
      link = template.content.querySelector("a[href]")?.getAttribute("href");
      if (img) image = img.getAttribute("src");
      const svg = template.content.querySelector("svg");
      if (!img && svg) {
        // Decode isolated icon markup as an image, never as a live document.
        const icon = new XMLSerializer().serializeToString(svg);
        image = "data:image/svg+xml," + encodeURIComponent(icon);
      }
    }
    candidates.push(image, ...uris.slice(0, 4), data.getData("text/x-moz-url").split("\n")[0],
      link, data.getData("text/plain").trim());
    for (let value of candidates) {
      const picture = value === image;
      if (value?.trim().startsWith("//")) value = "https:" + value.trim();
      if (!value || !/^(https?:\/\/|blob:|data:image\/)/i.test(value.trim())) continue;
      try {
        const url = new URL(value);
        if (!url.username && !url.password) return {url, picture: picture || url.protocol === "data:"};
      } catch { /* try another representation */ }
    }
    return null;
  }
  choose.addEventListener("click", () => {
    choosing = showing;
    local.click();
  });
  local.addEventListener("change", () => {
    if (choosing && !choosing.cancelled && local.files.length) handOff(Array.from(local.files), choosing);
    choosing = null;
    local.value = "";
  });
  function handOff(files, point) {
    const data = new DataTransfer();
    for (const file of files) data.items.add(file);
    const event = new DragEvent("drop", {
      dataTransfer: data, clientX: point.x, clientY: point.y, detail: point.ticket,
      bubbles: true, cancelable: true
    });
    prepared.add(event);
    canvas.focus();
    canvas.dispatchEvent(event);
    notices.delete(point);
    refresh();
  }
  async function read(response, type) {
    if (Number(response.headers.get("content-length")) > limit) throw new RangeError();
    if (!response.body) throw new Error("No file data");
    const reader = response.body.getReader();
    const parts = [];
    let size = 0;
    try {
      for (;;) {
        const {value, done} = await reader.read();
        if (done) break;
        size += value.length;
        if (size > limit) throw new RangeError();
        parts.push(value);
      }
    } finally {
      reader.cancel().catch(() => {});
    }
    if (!size) throw new Error("Empty file");
    return new Blob(parts, {type});
  }
  async function asPng(blob) {
    const picture = new Image();
    const url = URL.createObjectURL(blob);
    try {
      picture.src = url;
      await picture.decode();
      const frame = document.createElement("canvas");
      const w = picture.naturalWidth, h = picture.naturalHeight;
      if (!w || !h || w * h > 32000000) throw new RangeError();
      frame.width = w;
      frame.height = h;
      frame.getContext("2d").drawImage(picture, 0, 0);
      const png = await new Promise(resolve => frame.toBlob(resolve, "image/png"));
      if (!png) throw new Error("Cannot convert image");
      return png;
    } finally {
      URL.revokeObjectURL(url);
    }
  }
  async function prepare(blob, name, picture = false) {
    let type = blob.type.split(";")[0].trim().toLowerCase();
    const first = new Uint8Array(await blob.slice(0, 16).arrayBuffer());
    const sig = String.fromCharCode(...first);
    if (sig.startsWith("\x89PNG\r\n\x1a\n")) type = /\.apng$/i.test(name) || type === "image/apng" ? "image/apng" : "image/png";
    else if (sig.startsWith("\xff\xd8\xff")) type = "image/jpeg";
    else if (sig.startsWith("GIF8")) type = "image/gif";
    else if (sig.startsWith("RIFF") && sig.slice(8,12) === "WEBP") type = "image/webp";
    else if (sig.startsWith("8BPS")) type = "image/vnd.adobe.photoshop";
    else if (sig.startsWith("qoif")) type = "image/qoi";
    else if (sig.startsWith("BM") && sig.slice(6, 10) === "\0\0\0\0") type = "image/bmp";
    else if (sig.startsWith("II*\0") || sig.startsWith("MM\0*")) type = "image/tiff";
    if (!picture && type === "image/svg+xml" && !/\.svg$/i.test(name)) name += ".svg";
    // Leave specialist formats to Sue, even with uncommon server MIME types.
    const native = (!picture && /\.svg$/i.test(name)) || /\.(clip|jxl|psd|psb|tiff?|exr|tga|qoi|ico|p[pgnba]m|suebrush|suepack|sut|abr|gbr|gih)$/i.test(name);
    if (!native && type.startsWith("image/") && !types[type]) {
      blob = await asPng(blob);
      type = "image/png";
    }
    const ext = types[type];
    let base = name.split(/[\\/]/).pop().replace(/[\x00-\x1f:*?"<>|]/g, "_").trim();
    const suffix = base.match(/\.([a-z0-9]{1,12})$/i)?.[1].toLowerCase();
    const image = type.startsWith("image/");
    if (!base || base.length > 120) base = (image ? "Dropped image" : "Dropped file") + (suffix ? "." + suffix : "");
    if (ext && (!suffix || (image && suffix !== ext && !(ext === "psd" && suffix === "psb")))) {
      base = (suffix ? base.slice(0, -suffix.length - 1) : base) + "." + ext;
    }
    if (!/\.[a-z0-9]{1,12}$/i.test(base)) throw new Error("Missing file type");
    return new File([blob], base, {type});
  }
  async function load({url, picture}, point) {
    const job = point.job = new AbortController();
    const timer = setTimeout(() => job.abort(), 25000);
    message(point);
    try {
      const response = await fetch(url, {
        signal: job.signal, credentials: "omit", referrerPolicy: "no-referrer"
      });
      const type = (response.headers.get("content-type") || "").split(";")[0].toLowerCase();
      if (!response.ok || type === "text/html" || type === "application/xhtml+xml") throw new Error("Not a file");
      let name = response.headers.get("content-disposition")?.match(/filename\*?=(?:UTF-8''|")?([^";]+)/i)?.[1];
      if (!name) name = url.protocol === "data:" ? "Dropped image" : url.pathname.split("/").pop();
      if (!name.includes(".") && response.url && /^https?:/.test(response.url)) {
        const redirected = new URL(response.url).pathname.split("/").pop();
        if (/\.[a-z0-9]{1,12}$/i.test(redirected)) name = redirected;
      }
      try { name = decodeURIComponent(name); } catch { /* keep literal name */ }
      const file = await prepare(await read(response, type), name, picture);
      if (job.signal.aborted) throw new Error("Stopped");
      handOff([file], point);
    } catch (err) {
      if (point.cancelled) return;
      message(point, err instanceof RangeError ? "This file is too large for a web link. Save it and drop the local file." :
        "Couldn’t read this link. Copy the image on the other page and paste here, or drop the saved file.");
    } finally {
      clearTimeout(timer);
    }
  }
  document.addEventListener("drop", e => {
    if (!e.dataTransfer || document.getElementById("loading")) return;
    const data = e.dataTransfer;
    if (prepared.has(e)) return;
    if (data.files.length) {
      if (showing?.error) dismiss();
      // File data wins over HTML. Some browsers supply named blobs with
      // no extension. Preserve order and keep the whole batch together.
      const files = Array.from(data.files);
      const needsName = f => !/\.[a-z0-9]{1,12}$/i.test(f.name) && (types[f.type] || f.type.startsWith("image/"));
      if (files.some(needsName)) {
        e.preventDefault();
        e.stopImmediatePropagation();
        const point = begin(e.clientX, e.clientY);
        Promise.all(files.map(f => needsName(f) ? prepare(f, f.name).catch(() => f) : f))
          .then(batch => handOff(batch, point))
          .catch(() => message(point, "Couldn’t import the dropped file. Try choosing the saved file."));
      }
      return;
    }
    e.preventDefault();
    e.stopImmediatePropagation();
    const point = begin(e.clientX, e.clientY);
    const item = source(data);
    if (item) load(item, point);
    else message(point, "No usable file came through. Paste a copied image here or drop a saved file.");
  }, true);
  document.addEventListener("paste", e => {
    if (document.getElementById("loading")) return;
    const file = Array.from(e.clipboardData?.files || []).find(f => f.type.startsWith("image/"));
    if (!file) return;
    e.preventDefault();
    // Let the Rust clipboard listener clear the pending keyboard paste.
    const point = showing?.error ? showing : begin(innerWidth / 2, innerHeight / 2);
    notices.delete(point);
    refresh();
    prepare(file, file.name, true).then(f => handOff([f], point))
      .catch(() => {
        message(point, "Couldn’t import the copied image. Try choosing the saved file.");
      });
  }, true);
})();
