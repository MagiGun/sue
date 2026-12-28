const $ = id => document.getElementById(id);
const clamp = (x, lo, hi) => Math.max(lo, Math.min(hi, x));
const unit = x => clamp(x, 0, 1);
const block = $('puppet');
const puppet = JSON.parse(block.textContent);
block.textContent = '';
block.remove();

const littleEndian = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;
function numbers(text, Type) {
    let bytes;
    if (Uint8Array.fromBase64) {
        bytes = Uint8Array.fromBase64(text);
    } else {
        const raw = atob(text);
        bytes = new Uint8Array(raw.length);
        for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
    }
    if (!littleEndian) {
        const width = Type.BYTES_PER_ELEMENT;
        for (let i = 0; i < bytes.length; i += width) bytes.subarray(i, i + width).reverse();
    }
    return new Type(bytes.buffer, bytes.byteOffset, bytes.length / Type.BYTES_PER_ELEMENT);
}

function loadParts() {
    return Promise.all(puppet.parts.map(part => {
        part.vertices = numbers(part.vertices, Float32Array);
        part.uvs = numbers(part.uvs, Float32Array);
        part.triangles = numbers(part.triangles, Uint16Array);
        part.xy = part.bindings.length ? part.vertices.slice() : part.vertices;
        part.revision = 0;
        for (const binding of part.bindings) {
            binding.control = puppet.parameters[binding.parameter];
            for (const form of binding.forms) form.deltas = numbers(form.deltas, Float32Array);
        }
        return new Promise((resolve, reject) => {
            const image = part.image = new Image();
            image.decoding = 'async';
            image.onload = resolve;
            image.onerror = reject;
            image.src = part.texture;
            part.texture = null;
        });
    }));
}

// Stops need not be evenly spaced, and the neutral stop can be at either end.
function sample(p, value) {
    const a = p.axis;
    value = clamp(value, a[0], a[a.length - 1]);
    p.changed = value !== p.value;
    if (!p.changed) return;
    p.value = value;
    let lo = 0, hi = a.length - 1;
    while (hi - lo > 1) {
        const mid = (lo + hi) >>> 1;
        if (a[mid] > value) hi = mid;
        else lo = mid;
    }
    p.lo = lo;
    p.hi = hi;
    p.mix = lo === hi ? 0 : (value - a[lo]) / (a[hi] - a[lo]);
}

function addShape(xy, deltas, weight) {
    if (weight) {
        for (let i = 0; i < deltas.length; i++) xy[i] += weight * deltas[i];
    }
}

function deform() {
    let dirty = false;
    for (const part of puppet.parts) {
        if (part.revision && !part.bindings.some(binding => binding.control.changed)) continue;
        if (part.xy !== part.vertices) part.xy.set(part.vertices);
        part.alpha = part.opacity;
        for (const binding of part.bindings) {
            const {lo, hi, mix} = binding.control;
            const a = binding.forms[lo], b = binding.forms[hi];
            addShape(part.xy, a.deltas, 1 - mix);
            addShape(part.xy, b.deltas, mix);
            part.alpha *= a.opacity * (1 - mix) + b.opacity * mix;
        }
        part.revision++;
        dirty = true;
    }
    return dirty;
}
