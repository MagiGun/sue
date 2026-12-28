// Canvas fallback for software browser sources. Only meshes that really
// bend need triangle clips. Keep rigid parts to a single image draw.
function canvas2D(canvas) {
    const screen = canvas.getContext('2d', { alpha: true });
    const surface = () => document.createElement('canvas').getContext('2d', { alpha: true });
    const scratch = surface();
    const matte = puppet.parts.some(p => p.clip_to !== null) ? surface() : null;
    const m = new Float64Array(6);
    const full = puppet.parts.map(p => {
        const t = p.triangles, uv = p.uvs;
        let area = 0;
        for (let k = 0; k < t.length; k += 3) {
            const a = t[k] * 2, b = t[k + 1] * 2, c = t[k + 2] * 2;
            area += Math.abs((uv[b] - uv[a]) * (uv[c + 1] - uv[a + 1]) -
                (uv[c] - uv[a]) * (uv[b + 1] - uv[a + 1]));
        }
        return Math.abs(area - 2) < 1e-5;
    });

    // Invert the triangle's UV basis, then map texture coordinates into
    // the deformed picture. Avoid an allocation per triangle per frame.
    function matrix(p, k) {
        const t = p.triangles, uv = p.uvs, xy = p.xy;
        const i = t[k] * 2, j = t[k + 1] * 2, l = t[k + 2] * 2;
        const u = uv[i], v = uv[i + 1];
        const a = uv[j] - u, b = uv[j + 1] - v, c = uv[l] - u, d = uv[l + 1] - v;
        const det = a * d - b * c;
        if (Math.abs(det) < 1e-12) return false;
        const x = xy[i], y = xy[i + 1];
        const ax = xy[j] - x, ay = xy[j + 1] - y, bx = xy[l] - x, by = xy[l + 1] - y;
        m[0] = (ax * d - bx * b) / det;
        m[1] = (ay * d - by * b) / det;
        m[2] = (bx * a - ax * c) / det;
        m[3] = (by * a - ay * c) / det;
        m[4] = x - m[0] * u - m[2] * v;
        m[5] = y - m[1] * u - m[3] * v;
        return Math.abs(m[0] * m[3] - m[1] * m[2]) > 1e-10;
    }
    function affine(i, p, scale) {
        if (!full[i] || !matrix(p, 0)) return false;
        const uv = p.uvs;
        for (let k = 0; k < uv.length; k += 2) {
            const u = uv[k], v = uv[k + 1];
            if (Math.abs(m[0]*u + m[2]*v + m[4] - p.xy[k]) * scale > .04 ||
                Math.abs(m[1]*u + m[3]*v + m[5] - p.xy[k + 1]) * scale > .04) return false;
        }
        return true;
    }
    function transform(ctx, f) {
        const s = f.scale;
        ctx.setTransform(m[0]*s, m[1]*s, m[2]*s, m[3]*s, m[4]*s + f.x, m[5]*s + f.y);
    }
    function paint(ctx, p, frame, rigid) {
        if (rigid) {
            transform(ctx, frame);
            ctx.drawImage(p.image, 0, 0, 1, 1);
            ctx.setTransform(1, 0, 0, 1, 0, 0);
            return;
        }
        // Shared antialiased edges have complementary coverage. Accumulate
        // them once in premultiplied space before applying layer opacity.
        ctx.globalCompositeOperation = 'lighter';
        const uv = p.uvs, t = p.triangles;
        for (let k = 0; k < t.length; k += 3) {
            if (!matrix(p, k)) continue;
            const a = t[k] * 2, b = t[k + 1] * 2, c = t[k + 2] * 2;
            ctx.save();
            transform(ctx, frame);
            ctx.beginPath();
            ctx.moveTo(uv[a], uv[a + 1]);
            ctx.lineTo(uv[b], uv[b + 1]);
            ctx.lineTo(uv[c], uv[c + 1]);
            ctx.closePath();
            ctx.clip();
            ctx.drawImage(p.image, 0, 0, 1, 1);
            ctx.restore();
        }
        ctx.globalCompositeOperation = 'source-over';
    }
    function render(f) {
        const w = f.width, h = f.height;
        if (scratch.canvas.width !== w || scratch.canvas.height !== h ||
            (matte && (matte.canvas.width !== w || matte.canvas.height !== h))) {
            for (const ctx of [scratch, matte]) {
                if (ctx) {
                    ctx.canvas.width = w;
                    ctx.canvas.height = h;
                }
            }
        }
        screen.clearRect(0, 0, w, h);
        screen.imageSmoothingQuality = 'high';
        let base = -1;
        for (let i = 0; i < puppet.parts.length; i++) {
            const p = puppet.parts[i], clip = p.clip_to;
            if (!p.alpha || (clip !== null && !puppet.parts[clip].alpha)) continue;
            screen.globalAlpha = p.alpha;
            const rigid = affine(i, p, f.scale);
            if (rigid && clip === null) {
                paint(screen, p, f, true);
                continue;
            }
            // Only transfer the affected rectangle, particularly important
            // for tiny eyes or highlights on a large portrait.
            let left = w, top = h, right = 0, bottom = 0;
            for (let k = 0; k < p.xy.length; k += 2) {
                const x = p.xy[k] * f.scale + f.x, y = p.xy[k + 1] * f.scale + f.y;
                left = Math.min(left, x);
                top = Math.min(top, y);
                right = Math.max(right, x);
                bottom = Math.max(bottom, y);
            }
            const x = Math.max(0, Math.floor(left) - 1), y = Math.max(0, Math.floor(top) - 1);
            const width = Math.min(w, Math.ceil(right) + 1) - x;
            const height = Math.min(h, Math.ceil(bottom) + 1) - y;
            if (width <= 0 || height <= 0) continue;
            scratch.clearRect(x, y, width, height);
            paint(scratch, p, f, rigid);
            if (clip !== null) {
                const source = puppet.parts[clip];
                if (base !== clip) {
                    matte.clearRect(0, 0, w, h);
                    paint(matte, source, f, affine(clip, source, f.scale));
                    base = clip;
                }
                scratch.globalCompositeOperation = 'destination-in';
                scratch.drawImage(matte.canvas, x, y, width, height, x, y, width, height);
                scratch.globalCompositeOperation = 'source-over';
                screen.globalAlpha = p.alpha * source.alpha;
            }
            screen.drawImage(scratch.canvas, x, y, width, height, x, y, width, height);
        }
    }
    return { render, name: 'Canvas 2D' };
}
