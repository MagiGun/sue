// Included only by a running Sue host with VMC explicitly enabled.
// The address is always relative to the page's private loopback origin.
const localInput = (() => {
    const label = $('vmcStatus'), center = $('vmcCenter'), enabled = $('vmcEnabled');
    const mirror = $('vmcMirror'), reset = $('vmcReset');
    let stream = null, raw = null, zero = null, arrived = 0, mapped = null;
    const report = text => {
        if (label.textContent !== text) label.textContent = text;
        center.disabled = !raw;
        reset.disabled = !zero;
    };
    function forget(message) {
        raw = mapped = null;
        report(message);
    }
    function convert() {
        if (!raw) return;
        const d = i => raw[i] === null ? 0 : raw[i] - (zero?.[i] || 0);
        // Set neutral before limiting travel. Resting near 180 degrees
        // must not produce a full turn when crossing the angle wrap.
        const angle = i => clamp(((d(i) + 540) % 360) - 180, -30, 30);
        const high = i => unit(d(i) / Math.max(.25, 1 - (zero?.[i] || 0)));
        const blink = i => raw[i] === null ? null : high(i);
        const flip = mirror.checked, sign = flip ? -1 : 1;
        mapped = {
            head_yaw: sign * angle(0), head_pitch: angle(1), head_roll: sign * angle(2),
            gaze_x: sign * d(3), gaze_y: d(4), body_lean: sign * d(11),
            blink_l: blink(flip ? 6 : 5), blink_r: blink(flip ? 5 : 6),
            brow_l: d(flip ? 8 : 7), brow_r: d(flip ? 7 : 8),
            smile: high(9), mouth_open: high(10)
        };
        report(zero ? 'Centered' : 'Live');
    }
    function pause() {
        stream?.close();
        stream = null;
        forget(enabled.checked ? 'Hidden' : 'Off');
    }
    function connect() {
        if (stream || !enabled.checked || !visible()) return;
        if (location.protocol !== 'http:' || location.hostname !== '127.0.0.1' || !window.EventSource) {
            forget('Use the address from Sue');
            return;
        }
        report('Waiting for sender');
        const link = stream = new EventSource('./motion');
        link.onmessage = ({data}) => {
            if (stream !== link || data.length > 1024) return;
            let values;
            try { values = JSON.parse(data); } catch (_) { values = null; }
            if (!Array.isArray(values) || values.length !== 15 || !values.every(v => v === null || Number.isFinite(v))) {
                forget('Waiting for sender');
                return;
            }
            raw = values;
            arrived = performance.now();
            convert();
        };
        link.onerror = () => {
            if (stream !== link) return;
            // A new Sue session always has a different local address.
            pause();
            enabled.checked = false;
            report('Source stopped');
        };
    }
    center.onclick = () => {
        if (raw) { zero = raw; convert(); }
    };
    reset.onclick = () => { zero = null; reset.disabled = true; convert(); };
    mirror.onchange = convert;
    enabled.onchange = () => enabled.checked ? connect() : pause();
    return {
        sync() {
            if (visible() && ready) connect();
            else pause();
        },
        pose(now) {
            if (mapped && now - arrived > 600) forget('Waiting for sender');
            return mapped;
        }
    };
})();
