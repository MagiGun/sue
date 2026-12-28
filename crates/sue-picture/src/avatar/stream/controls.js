const stage = $('stage'), tray = $('tray'), talk = $('talk');
const settings = { pose: Object.create(null) };
const localKey = 'sue.avatar.v1:' + location.pathname;
const presets = Object.keys(expressions);
const ranges = [
    ['zoom', 'Zoom', .5, 3, 1], ['x', 'Pan across', -1, 1, 0],
    ['y', 'Pan down', -1, 1, 0], ['gain', 'Sensitivity', .25, 4, 1]
];
const labels = {
    title: 'Sue | Stream avatar', unnamed: 'Untitled avatar', saved: 'Settings saved in this browser.',
    forgotten: 'Saved settings removed.', unavailable: 'This browser cannot save local settings.',
    failure: 'Could not load the artwork. Open this file again or export a smaller avatar.',
    renderFailure: 'Could not draw this avatar. Try a smaller browser source.',
    unbound: 'This avatar has no mouth control.'
};
const sliders = [];
let noticeTimer, playback = null;

function defaults() {
    const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    settings.motion = settings.follow = !reduced;
    settings.expression = 'neutral';
    for (const [key, , , , value] of ranges) settings[key] = value;
    for (const p of puppet.parameters) settings.pose[p.id] = p.default;
}

function applyOptions(get) {
    const number = (v, lo, hi, fallback) => {
        if (typeof v === 'string' && v.trim()) v = Number(v);
        return Number.isFinite(v) ? clamp(v, lo, hi) : fallback;
    };
    for (const k of ['motion', 'follow']) {
        const value = get(k);
        if (value === true || value === '1') settings[k] = true;
        if (value === false || value === '0') settings[k] = false;
    }
    const preset = get('expression');
    if (presets.includes(preset)) settings.expression = preset;
    for (const [key, , min, max] of ranges) {
        settings[key] = number(get(key), min, max, settings[key]);
    }
    for (const p of puppet.parameters) {
        const axis = p.axis;
        settings.pose[p.id] = number(get(p.id, true), axis[0], axis[axis.length - 1], settings.pose[p.id]);
    }
}

function configure(params) {
    defaults();
    try {
        const saved = JSON.parse(localStorage.getItem(localKey));
        if (saved) {
            applyOptions((key, pose) => pose ? saved.pose?.[key] : saved[key]);
            $('forget').hidden = false;
        }
    } catch (_) {
        // Sandboxed browser sources can decline local storage.
    }
    // Only these typed controls can be configured. Microphone state
    // and executable content are never read from the URL or storage.
    applyOptions(key => params.get(key));
    refresh();
    playback?.configure(params.get('take') === '1');
    inspect(params.get('controls') === '1');
}

function remember(save) {
    let message = save ? labels.saved : labels.forgotten;
    try {
        if (save) localStorage.setItem(localKey, JSON.stringify(settings));
        else localStorage.removeItem(localKey);
        $('forget').hidden = !save;
    } catch (_) {
        message = labels.unavailable;
    }
    $('notice').textContent = message;
    $('notice').hidden = false;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => { $('notice').hidden = true; }, 3600);
}

function inspect(open) {
    releaseKeys();
    tray.hidden = !open;
    $('backdrop').hidden = !open;
    document.body.classList.toggle('inspect', open);
    if (open) $('hide').focus({ preventScroll: true });
    else if (tray.contains(document.activeElement)) stage.focus({ preventScroll: true });
    resize();
}

function slider(parent, owner, key, name, min, max) {
    const label = document.createElement('label');
    const title = document.createElement('span');
    const input = document.createElement('input');
    const output = document.createElement('output');
    title.textContent = name;
    title.dir = 'auto';
    label.className = 'slider';
    input.type = 'range';
    input.min = min;
    input.max = max;
    input.step = 'any';
    input.disabled = min === max;
    input.setAttribute('aria-label', name);
    function sync() {
        input.value = owner[key];
        output.value = String(Number(owner[key].toFixed(2)));
    }
    input.addEventListener('input', () => {
        if (owner === settings.pose) playback?.stop();
        owner[key] = input.valueAsNumber;
        sync();
        invalidate();
    });
    label.append(title, input, output);
    parent.append(label);
    sliders.push(sync);
}

// Use opaque preset IDs so an artist's name can never collide with a
// built-in expression, become a property name or be interpreted as HTML.
const savedFaces = [];
function customFaces() {
    for (const face of puppet.expressions || []) {
        const i = savedFaces.length;
        const id = 'saved' + (i + 1);
        const offsets = Object.create(null);
        puppet.parameters.forEach((p, index) => { offsets[p.id] = face.values[index] - p.default; });
        expressions[id] = offsets;
        savedFaces.push(id);
        presets.push(id);
        const name = document.createElement('span');
        name.dir = 'auto';
        name.textContent = face.name;
        const button = document.createElement('button');
        button.dataset.pose = id;
        if (i < 5) {
            const key = document.createElement('kbd');
            key.textContent = String((6 + i) % 10);
            button.append(key);
        }
        button.append(name);
        $('named').append(button);
    }
    $('custom').hidden = savedFaces.length === 0;
}
function expression(id, manual = true) {
    if (manual) playback?.stop();
    settings.expression = id;
    for (const group of [$('expressions'), $('named')]) {
        for (const button of group.children) {
            const selected = id === button.dataset.pose;
            button.setAttribute('aria-pressed', String(selected));
            if (selected && !tray.hidden && group.id === 'named') {
                button.scrollIntoView({ block: 'nearest' });
            }
        }
    }
}
function refresh() {
    for (const id of ['motion', 'follow']) $(id).checked = settings[id];
    for (const sync of sliders) sync();
    expression(settings.expression, false);
    invalidate();
}
function reset() {
    playback?.stop();
    releaseKeys();
    stopMic();
    if (tracking) stopTracking();
    $('vtsMirror').checked = false;
    defaults();
    refresh();
}
function hold(on) {
    if (on) playback?.stop();
    talking = on;
    talk.setAttribute('aria-pressed', String(manualMouth()));
}

function keyboard(event) {
    const key = event.key.toLowerCase();
    if (event.type === 'keyup') {
        keys.delete(key);
        if (key === ' ') hold(talking);
        if (key === 'enter' && event.target === talk) hold(false);
        return;
    }
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    if (event.target === $('itemTarget')) return;
    if (event.target.type === 'number' && key !== 'escape') return;
    if (key.startsWith('arrow') && event.target.type === 'range') return;
    if (key === ' ' && (event.target.type === 'checkbox' || (playback && event.target.closest?.('#take button')))) return;
    if (key === ' ' || key.startsWith('arrow')) event.preventDefault();
    if (event.repeat) return;
    if (key === 'h') inspect(tray.hidden);
    else if (key === 'k') playback?.toggle();
    else if (key === 'escape') inspect(false);
    else if (key === 'r') reset();
    else if (key === 'x') stopMic();
    else if (key === 't' && tracking) stopTracking();
    else if (key === 'enter' && event.target === stage) inspect(tray.hidden);
    else if (key === 'enter' && event.target === talk) hold(true);
    else if (/^[0-9]$/.test(key)) {
        const preset = presets[(Number(key) || 10) - 1];
        if (preset) expression(preset);
    } else if ((key === '[' || key === ']') && savedFaces.length) {
        const i = savedFaces.indexOf(settings.expression), n = savedFaces.length;
        const next = key === ']' ? i + 1 : (i < 0 ? n - 1 : i - 1);
        expression(savedFaces[(next + n) % n]);
    }
    else if (key === ' ' || key === 'b' || key.startsWith('arrow')) {
        playback?.stop();
        keys.add(key);
        if (key === 'b') blink();
        if (key === ' ') hold(talking);
    }
}

function gestures() {
    let startX, startY, moved = false;
    const onButton = e => e.target.closest('button');
    stage.addEventListener('pointerdown', e => {
        if (e.button !== 0 || !e.isPrimary || onButton(e)) return;
        startX = e.clientX;
        startY = e.clientY;
        pointer.id = e.pointerId;
        moved = false;
        stage.setPointerCapture(e.pointerId);
    });
    stage.addEventListener('pointermove', e => {
        if (!e.isPrimary || onButton(e)) return;
        if (e.pointerId === pointer.id && Math.hypot(e.clientX - startX, e.clientY - startY) > 5) {
            playback?.stop();
            moved = pointer.drag = true;
        }
        if (playback?.active) return;
        if (e.pointerType === 'touch' && !pointer.drag) return;
        const rect = stage.getBoundingClientRect();
        const w = puppet.size[0] * frame.scale, h = puppet.size[1] * frame.scale;
        pointer.x = 2 * ((e.clientX - rect.left) * frame.width / rect.width - frame.x) / w - 1;
        pointer.y = 2 * ((e.clientY - rect.top) * frame.height / rect.height - frame.y) / h - 1;
        pointer.until = performance.now() + 1500;
    });
    const release = e => {
        if (e.pointerId === pointer.id) {
            pointer.id = null;
            pointer.drag = false;
            if (e.pointerType === 'touch') pointer.until = 0;
        }
    };
    for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) {
        stage.addEventListener(name, release);
        talk.addEventListener(name, () => hold(false));
    }
    stage.addEventListener('pointerleave', () => { pointer.until = 0; });
    stage.addEventListener('click', e => {
        if (!onButton(e) && !moved) inspect(tray.hidden);
        moved = false;
    });
    talk.addEventListener('pointerdown', e => {
        if (e.button !== 0 || !e.isPrimary) return;
        talk.setPointerCapture(e.pointerId);
        hold(true);
    });
    talk.addEventListener('contextmenu', e => e.preventDefault());
}

function controls() {
    $('name').textContent = puppet.name || labels.unnamed;
    document.title = puppet.name ? puppet.name + ' | Sue' : labels.title;
    $('hide').addEventListener('click', () => inspect(false));
    $('backdrop').addEventListener('click', () => {
        $('backdrop').setAttribute('aria-pressed', String(stage.classList.toggle('light')));
    });
    $('reset').addEventListener('click', reset);
    $('save').addEventListener('click', () => remember(true));
    $('forget').addEventListener('click', () => remember(false));
    for (const id of ['motion', 'follow']) {
        $(id).addEventListener('change', () => {
            playback?.stop();
            settings[id] = $(id).checked;
        });
    }
    customFaces();
    for (const group of [$('expressions'), $('named')]) {
        for (const button of group.children) {
            button.addEventListener('click', () => expression(button.dataset.pose));
        }
    }
    for (const [key, name, min, max] of ranges) {
        slider($(key === 'gain' ? 'sensitivity' : 'framing'), settings, key, name, min, max);
    }
    for (const p of puppet.parameters) {
        slider($('pose'), settings.pose, p.id, p.name || p.id, p.axis[0], p.axis[p.axis.length - 1]);
    }
    const hasMouth = puppet.parts.some(p => p.bindings.some(b => puppet.parameters[b.parameter].id === 'mouth_open'));
    if (hasMouth) {
        $('mic').addEventListener('click', clickMic);
        micStatus('off');
    } else {
        $('mic').disabled = true;
        $('micStatus').textContent = labels.unbound;
    }
    trackingControls();
    gestures();
    window.addEventListener('keydown', keyboard);
    window.addEventListener('keyup', keyboard);
    window.addEventListener('blur', releaseKeys);
}
