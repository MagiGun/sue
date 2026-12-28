// Connecting reads tracking only. A separate opt-in in item.js can pause
// and select frames on one item. Never save credentials or discover hosts.
const vtsAPI = 'VTubeStudioPublicAPI';
const plugin = { pluginName: 'Sue Avatar', pluginDeveloper: 'Sue' };
const trackingText = {
    off: ['Off', 'Disconnected. The next connection requires approval in VTube Studio.'],
    port: ['Check port', 'Enter the VTube Studio API port from 1 to 65535.'],
    opening: ['Connecting', 'Checking VTube Studio on this computer.'],
    approval: ['Allow access', 'Approve Sue Avatar in VTube Studio. The token stays in this tab until you stop.'],
    waiting: ['Waiting', 'Connected. Waiting for a fresh face sample.'],
    live: ['Live', 'Tracking your face. Drag, arrow keys and expressions still work.'],
    centered: ['Live', 'Neutral set for this session. Press T to stop tracking.'],
    lost: ['No face', 'Face lost. Manual controls work while VTube Studio looks for your face.'],
    retry: ['Reconnecting', 'Connection interrupted. Retrying on the same port.'],
    unavailable: ['Offline', 'Check the port and Allow Plugin API access. Some browsers block local connections.'],
    rejected: ['No access', 'Approval was denied, revoked or expired. Connect again to request access.'],
    busy: ['Busy', 'Finish the open plugin request in VTube Studio before connecting again.'],
    invalid: ['Stopped', 'Unexpected VTube Studio response. Check your app version and port.'],
    hidden: ['Off', 'Tracking stopped while hidden. Connect again to resume.']
};
let tracking = null;
function trackingStatus(mode) {
    if (tracking?.mode === mode) return;
    if (tracking) tracking.mode = mode;
    const [state, message] = trackingText[mode];
    $('vtsState').textContent = state;
    $('vtsStatus').textContent = message;
    $('tracking').toggleAttribute('data-active', !!tracking);
    $('vtsPort').disabled = !!tracking;
    $('vtsConnect').textContent = tracking ? 'Stop tracking' : 'Connect';
    $('vtsConnect').setAttribute('aria-pressed', String(!!tracking));
    $('vtsCenter').disabled = !tracking?.pose;
}
function closeLink(s) {
    itemLink.disconnect();
    clearTimeout(s.timer);
    s.raw = s.pose = s.pending = null;
    const ws = s.ws;
    s.ws = null;
    if (ws) {
        ws.onopen = ws.onmessage = ws.onerror = ws.onclose = null;
        ws.close();
    }
}
function stopTracking(mode = 'off') {
    if (tracking) {
        closeLink(tracking);
        tracking.token = tracking.center = null;
        tracking = null;
    }
    trackingStatus(mode);
}
function interrupted(s) {
    if (s !== tracking) return;
    if (!visible()) return stopTracking('hidden');
    if (!s.approved || s.retries >= 2) return stopTracking('unavailable');
    closeLink(s);
    trackingStatus('retry');
    s.timer = setTimeout(() => connectLocal(s), [900, 2400][s.retries++]);
}
function clickTracking(event) {
    if (tracking) return stopTracking();
    if (!event.isTrusted || !visible()) return;
    const text = $('vtsPort').value;
    if (!/^[0-9]{1,5}$/.test(text) || +text < 1 || +text > 65535) return trackingStatus('port');
    tracking = { port: Number(text), serial: 0, retries: 0 };
    connectLocal(tracking);
}
function connectLocal(s) {
    if (s !== tracking) return;
    if (!visible()) return stopTracking('hidden');
    trackingStatus('opening');
    let ws;
    try {
        ws = s.ws = new WebSocket('ws://127.0.0.1:' + s.port);
    } catch (_) {
        return stopTracking('unavailable');
    }
    s.timer = setTimeout(() => interrupted(s), 4000);
    ws.onopen = () => { if (s.ws === ws) requestVTS(s, 'APIState'); };
    ws.onerror = ws.onclose = () => { if (s.ws === ws) interrupted(s); };
    ws.onmessage = event => {
        if (s.ws !== ws) return;
        if (!visible()) return stopTracking('hidden');
        try {
            if (typeof event.data !== 'string' || event.data.length > 1048576) return stopTracking('invalid');
            receiveVTS(s, JSON.parse(event.data));
        } catch (_) {
            stopTracking('invalid');
        }
    };
}

function requestVTS(s, type, data) {
    clearTimeout(s.timer);
    s.type = type;
    s.pending = 'Sue' + (++s.serial);
    s.timer = type === 'AuthenticationToken'
        ? setTimeout(() => stopTracking('rejected'), 120000)
        : setTimeout(() => interrupted(s), 4000);
    try {
        s.ws.send(JSON.stringify({
            apiName: vtsAPI, apiVersion: '1.0', requestID: s.pending,
            messageType: type + 'Request', data
        }));
    } catch (_) {
        interrupted(s);
    }
}

// At most one pending tracker request. Poll the list at most 20 times per
// second and skip it entirely until the existing tracker sees a face.
function pollVTS(s) {
    if (s !== tracking || !s.ws) return;
    if (!visible()) return stopTracking('hidden');
    const now = performance.now();
    if (now >= s.checkFace) return requestVTS(s, 'FaceFound');
    if (s.found && now >= s.nextSample) {
        s.nextSample = now + 50;
        return requestVTS(s, 'InputParameterList');
    }
    const next = s.found ? Math.min(s.checkFace, s.nextSample) : s.checkFace;
    s.timer = setTimeout(() => pollVTS(s), Math.max(1, next - now));
}

function receiveVTS(s, msg) {
    if (!msg || msg.apiName !== vtsAPI || msg.apiVersion !== '1.0' || typeof msg.requestID !== 'string') {
        return stopTracking('invalid');
    }
    if (msg.requestID !== s.pending) return itemLink.receive(s, msg);
    clearTimeout(s.timer);
    s.pending = null;
    const data = msg.data;
    if (msg.messageType === 'APIError') {
        const code = data?.errorID;
        if (code === 1) return stopTracking('unavailable');
        if (code === 51) return stopTracking('busy');
        if ([8, 9, 50, 100].includes(code)) return stopTracking('rejected');
        return stopTracking('invalid');
    }
    if (msg.messageType !== s.type + 'Response' || !data || typeof data !== 'object') {
        return stopTracking('invalid');
    }
    switch (s.type) {
        case 'APIState':
            if (data.active !== true) return stopTracking('unavailable');
            if (!s.token) {
                trackingStatus('approval');
                return requestVTS(s, 'AuthenticationToken', plugin);
            }
            break;
        case 'AuthenticationToken':
            if (typeof data.authenticationToken !== 'string' || !/^[!-~]{1,64}$/.test(data.authenticationToken)) {
                return stopTracking('invalid');
            }
            s.token = data.authenticationToken;
            break;
        case 'Authentication':
            if (data.authenticated !== true) return stopTracking('rejected');
            s.approved = true;
            itemLink.connect(s);
            s.checkFace = s.nextSample = 0;
            trackingStatus('waiting');
            return pollVTS(s);
        case 'FaceFound':
            if (typeof data.found !== 'boolean') return stopTracking('invalid');
            s.found = data.found;
            s.checkFace = performance.now() + 400;
            if (!s.found) {
                s.retries = 0;
                s.raw = s.pose = null;
                trackingStatus('lost');
            }
            return pollVTS(s);
        case 'InputParameterList':
            s.raw = trackingInputs(data.defaultParameters);
            if (!s.raw) return stopTracking('invalid');
            s.retries = 0;
            s.arrived = performance.now();
            mapTracking(s);
            return pollVTS(s);
        default:
            return stopTracking('invalid');
    }
    requestVTS(s, 'Authentication', { ...plugin, authenticationToken: s.token });
}

const inputs = new Set([
    'FaceAngleX', 'FaceAngleY', 'FaceAngleZ', 'FacePositionX',
    'EyeLeftX', 'EyeLeftY', 'EyeRightX', 'EyeRightY', 'EyeOpenLeft', 'EyeOpenRight',
    'Brows', 'BrowLeftY', 'BrowRightY', 'MouthSmile', 'MouthOpen'
]);
function trackingInputs(list) {
    if (!Array.isArray(list) || list.length > 4096) return null;
    const raw = Object.create(null);
    for (const item of list) {
        if (!inputs.has(item?.name)) continue;
        const { name, value, min, max, defaultValue } = item;
        if (!Number.isFinite(value) || name in raw) return null;
        if (name.startsWith('FaceAngle')) raw[name] = clamp(value, -180, 180);
        else if (name.startsWith('EyeOpen') || name.startsWith('Mouth')) raw[name] = unit(value);
        else {
            const range = name === 'FacePositionX' ? 10 : 1;
            const hasRange = Number.isFinite(min) && Number.isFinite(max) && max > min;
            const lo = hasRange ? min : -range, hi = hasRange ? max : range;
            const mid = Number.isFinite(defaultValue) && lo < defaultValue && defaultValue < hi
                ? defaultValue : (lo + hi) / 2;
            const normalized = (value - mid) / (value > mid ? hi - mid : mid - lo);
            if (!Number.isFinite(normalized)) return null;
            raw[name] = clamp(normalized, -1, 1);
        }
    }
    return Object.keys(raw).length ? raw : null;
}

// Map vertical input as up-positive in the picture's down-positive Y.
// Mirroring swaps eye sides as well as the horizontal axes.
function mapTracking(s) {
    const src = s.raw, center = s.center;
    const flip = $('vtsMirror').checked;
    const sign = flip ? -1 : 1;
    const left = flip ? 'Right' : 'Left', right = flip ? 'Left' : 'Right';
    const delta = key => key in src ? src[key] - (center?.[key] ?? 0) : 0;
    const blink = key => key in src ? unit(1 - src[key] / Math.max(.25, center?.[key] ?? 1)) : null;
    const open = key => unit(delta(key) / Math.max(.2, 1 - (center?.[key] ?? 0)));
    const gaze = (l, r) => l in src && r in src ? (delta(l) + delta(r)) / 2 : delta(l) + delta(r);
    const brow = key => delta(key in src ? key : 'Brows');
    s.pose = {
        head_yaw: sign * delta('FaceAngleX'),
        head_pitch: -delta('FaceAngleY'),
        head_roll: -sign * delta('FaceAngleZ'),
        body_lean: sign * delta('FacePositionX'),
        gaze_x: sign * gaze('EyeLeftX', 'EyeRightX'),
        gaze_y: -gaze('EyeLeftY', 'EyeRightY'),
        blink_l: blink('EyeOpen' + left), blink_r: blink('EyeOpen' + right),
        brow_l: brow('Brow' + left + 'Y'), brow_r: brow('Brow' + right + 'Y'),
        mouth_open: open('MouthOpen'), smile: open('MouthSmile')
    };
    trackingStatus(center ? 'centered' : 'live');
}
function trackingFrame(now) {
    if (tracking?.pose && now - tracking.arrived > 400) {
        tracking.raw = tracking.pose = null;
        trackingStatus('waiting');
    }
    return tracking?.pose;
}
function trackingControls() {
    $('vtsConnect').addEventListener('click', clickTracking);
    $('vtsMirror').addEventListener('change', () => {
        if (trackingFrame(performance.now())) mapTracking(tracking);
    });
    $('vtsCenter').addEventListener('click', () => {
        if (!trackingFrame(performance.now())) return;
        tracking.center = tracking.raw;
        mapTracking(tracking);
    });
}
