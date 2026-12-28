let canvas = $('avatar'), renderer = null;
const frame = { width: 1, height: 1, scale: 1, x: 0, y: 0 };
let invalid = true, ready = false, pageGone = false, showing = true;
let queued = 0, previous = null, useCPU = false, requestedFPS = 0;

function visible() {
    return !document.hidden && !pageGone && showing;
}
function queue() {
    if (ready && !queued && visible()) queued = requestAnimationFrame(tick);
}
function invalidate() {
    invalid = true;
    queue();
}
function project() {
    const { width, height } = frame;
    const [w, h] = puppet.size;
    frame.scale = Math.min(width / w, height / h) * settings.zoom;
    frame.x = ((1 + settings.x) * width - w * frame.scale) * .5;
    frame.y = ((1 + settings.y) * height - h * frame.scale) * .5;
}

function resize() {
    const w = Math.max(1, stage.clientWidth), h = Math.max(1, stage.clientHeight);
    const budget = useCPU ? 4 * 1024 * 1024 : 8 * 1024 * 1024;
    const density = Math.min(2, window.devicePixelRatio || 1, 4096 / w, 4096 / h, Math.sqrt(budget / (w * h)));
    const width = Math.max(1, Math.round(w * density)), height = Math.max(1, Math.round(h * density));
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    frame.width = width;
    frame.height = height;
    project();
    invalidate();
}

function freshCanvas() {
    const old = canvas;
    canvas = document.createElement('canvas');
    canvas.id = 'avatar';
    old.replaceWith(canvas);
    renderer?.dispose?.();
    renderer = null;
}
function chooseRenderer(cpu) {
    if (renderer) freshCanvas();
    if (!cpu) {
        try { renderer = webGL(canvas); } catch (_) { renderer = null; }
        if (!renderer) freshCanvas();
    }
    useCPU = !renderer;
    if (useCPU) {
        renderer = canvas2D(canvas);
    } else {
        canvas.addEventListener('webglcontextlost', event => {
            if (event.target === canvas) chooseRenderer(true);
        }, { once: true });
    }
    $('engine').textContent = renderer.name + ' / ' + puppet.size.join(' x ') + ' px';
    resize();
}

function failure(message) {
    ready = false;
    localInput?.sync();
    if (mic) stopMic();
    if (tracking) stopTracking();
    $('vtsConnect').disabled = true;
    $('mic').disabled = true;
    $('problem').textContent = message;
    $('problem').hidden = false;
}
function tick(now) {
    queued = 0;
    if (!ready || !visible()) return;
    const elapsed = previous === null ? 0 : Math.max(0, now - previous);
    // A take already skips duplicate frames. A second cap could discard
    // drawings on displays whose refresh rate is not a multiple of 60 Hz.
    const keyed = playback?.active;
    const fps = requestedFPS || (useCPU ? 30 : 60);
    const throttle = !keyed || (requestedFPS && requestedFPS < puppet.take.fps);
    if (throttle && !invalid && previous !== null && elapsed + 1 < 1000 / fps) return queue();
    previous = now;
    const changed = keyed ? playback.draw(elapsed) : perform(Math.min(.1, elapsed / 1000), now);
    if (invalid || changed) {
        invalid = false;
        project();
        try {
            renderer.render(frame);
        } catch (_) {
            if (useCPU) return failure(labels.renderFailure);
            chooseRenderer(true);
        }
    }
    itemLink.sample();
    if (!playback?.paused) queue();
}

// Losing focus is common when streaming. Stop on actual page or source
// hide, including a grant still waiting for a browser permission prompt.
function visibility() {
    previous = null;
    localInput?.sync();
    if (visible()) return invalidate();
    if (mic) stopMic('hidden');
    if (tracking) stopTracking('hidden');
    releaseKeys();
    if (queued) cancelAnimationFrame(queued);
    queued = 0;
}
document.addEventListener('visibilitychange', visibility);
const leave = () => { pageGone = true; visibility(); };
const enter = () => { pageGone = false; visibility(); };
window.addEventListener('pagehide', leave);
window.addEventListener('pageshow', enter);
document.addEventListener('freeze', leave);
document.addEventListener('resume', enter);
window.addEventListener('obsExit', leave);
window.addEventListener('obsSourceVisibleChanged', event => {
    showing = event.detail?.visible !== false;
    if (!showing) inspect(false);
    visibility();
});
window.addEventListener('obsSourceActiveChanged', event => {
    if (event.detail?.active === false) {
        if (mic) stopMic('hidden');
        if (tracking) stopTracking('hidden');
    }
});
window.addEventListener('resize', resize);
if (window.ResizeObserver) new ResizeObserver(resize).observe(stage);

function options() {
    const params = new URLSearchParams(location.hash.slice(1));
    configure(params);
    const fps = Number(params.get('fps'));
    requestedFPS = Number.isFinite(fps) && fps > 0 ? clamp(fps, 12, 60) : 0;
    return params.get('renderer') === '2d';
}

controls();
let force2D = options();
window.addEventListener('hashchange', () => {
    const cpu = options();
    if (ready && cpu !== force2D) chooseRenderer(cpu);
    force2D = cpu;
});
loadParts().then(() => {
    chooseRenderer(force2D);
    ready = true;
    localInput?.sync();
    invalidate();
}).catch(() => failure(labels.failure));
