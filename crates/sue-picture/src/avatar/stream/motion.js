const expressions = {
    neutral: {},
    smile: { smile: 1, brow_l: .46, brow_r: .35, blink_l: .08, blink_r: .08 },
    wow: { brow_l: 1, brow_r: .93, mouth_open: .58, head_pitch: -4 },
    focus: { brow_l: -.84, brow_r: -.7, head_pitch: 3, blink_l: .13, blink_r: .13 },
    wink: { blink_l: 1, smile: .82, brow_l: -.2, brow_r: .54, head_roll: -5 }
};
const keys = new Set();
const pointer = { id: null, drag: false, x: 0, y: 0, until: 0 };
let talking = false;
function manualMouth() {
    return talking || keys.has(' ');
}
function releaseKeys() {
    keys.clear();
    talking = false;
    pointer.id = null;
    pointer.drag = false;
    pointer.until = 0;
    $('talk').setAttribute('aria-pressed', 'false');
}

const wave = t => .5 - .5 * Math.cos(Math.PI * unit(t));
let time = 0, blinkAt = Infinity, nextBlink = 2.35;
function blink() {
    blinkAt = time;
    nextBlink = time + 2.65 + Math.random() * 3.7;
}
function eyelids(automatic) {
    if (automatic && settings.motion && time >= nextBlink) blink();
    const age = time - blinkAt;
    if (age < 0) return 0;
    if (age < .074) return wave(age / .074);
    if (age < .109) return 1;
    if (age < .25) return 1 - wave((age - .109) / .141);
    blinkAt = Infinity;
    return 0;
}

function pendulum(frequency, drag) {
    let x = 0, v = 0;
    return (dt, aim) => {
        const steps = Math.max(1, Math.ceil(dt * 120));
        const h = dt / steps;
        for (let i = 0; i < steps; i++) {
            v += (frequency * frequency * (aim - x) - drag * v) * h;
            x += v * h;
        }
        if (!aim && Math.abs(x) + Math.abs(v) < 1e-5) x = v = 0;
        return x;
    };
}
const hair = pendulum(15, 11), charm = pendulum(10, 6);
const aim = Object.create(null);
let lastYaw, lastPitch;

function approach(p, target, dt, speed) {
    const previous = p.value;
    const value = previous === undefined || Math.abs(previous - target) < .0001
        ? target : previous + (target - previous) * (1 - Math.exp(-speed * dt));
    sample(p, value);
}

// Parameter values stay in authored units throughout. Gaze leads the turn,
// and loose parts respond to angular velocity rather than absolute angle.
function perform(dt, now) {
    time += dt;
    const preset = expressions[settings.expression];
    for (const p of puppet.parameters) {
        aim[p.id] = settings.pose[p.id] + (Object.prototype.hasOwnProperty.call(preset, p.id) ? preset[p.id] : 0);
    }
    const live = trackingFrame(now) ?? localInput?.pose(now);
    const idle = settings.motion ? wave(time / .85) : 0;
    const drift = live ? 0 : idle;
    const look = pointer.drag || (!live && settings.follow && pointer.until > now);
    const x = clamp((look ? pointer.x : 0) + Number(keys.has('arrowright')) - Number(keys.has('arrowleft')), -1, 1);
    const y = clamp((look ? pointer.y : 0) + Number(keys.has('arrowdown')) - Number(keys.has('arrowup')), -1, 1);
    const sway = Math.sin(time * 1.11) * drift;
    const breath = (.5 - .5 * Math.cos(time * Math.PI / 2.4)) * idle;
    const useBlink = !live || (live.blink_l === null && live.blink_r === null);
    const blinkLevel = keys.has('b') ? 1 : eyelids(useBlink);
    const voice = manualMouth() ? 1 : microphoneLevel();
    aim.head_yaw += x * 26 + sway * 2.1;
    aim.head_pitch += y * 19 + drift * Math.sin(time * 1.42) * 1.25;
    aim.head_roll += x * 4.6 + drift * Math.sin(time * .83) * 1.6;
    aim.gaze_x += x * .93 + drift * Math.sin(time * 1.15 + .65) * .12;
    aim.gaze_y += y * .94 + drift * Math.sin(time * 1.49) * .065;
    aim.body_lean += x * .33 + sway * .07;
    aim.breath += breath;
    if (live) {
        for (const key of ['head_yaw', 'head_pitch', 'head_roll', 'gaze_x', 'gaze_y', 'body_lean', 'brow_l', 'brow_r']) {
            aim[key] += live[key];
        }
        aim.smile = Math.max(aim.smile, live.smile);
    }
    aim.blink_l = Math.max(aim.blink_l, blinkLevel, live?.blink_l ?? 0);
    aim.blink_r = Math.max(aim.blink_r, blinkLevel, live?.blink_r ?? 0);
    aim.mouth_open = Math.max(aim.mouth_open, voice, live?.mouth_open ?? 0);

    let yaw = 0, pitch = 0;
    for (const p of puppet.parameters) {
        if (p.id === 'hair' || p.id === 'accessory') continue;
        let speed = 12;
        if (p.id.startsWith('blink_')) speed = 72;
        if (p.id.startsWith('gaze_')) speed = 24;
        if (p.id === 'body_lean') speed = 6;
        if (p.id === 'mouth_open') speed = aim.mouth_open > p.value ? 36 : 14;
        approach(p, aim[p.id], dt, speed);
        if (p.id === 'head_yaw') yaw = p.value;
        if (p.id === 'head_pitch') pitch = p.value;
    }
    const velocity = lastYaw === undefined || !dt ? 0
        : (yaw - lastYaw + .33 * (pitch - lastPitch)) / dt;
    lastYaw = yaw;
    lastPitch = pitch;
    const kick = clamp(-velocity * .0054, -.92, .92);
    aim.hair += hair(dt, kick) + idle * Math.sin(time * 1.58) * .075;
    aim.accessory += charm(dt, kick * .84) + idle * Math.sin(time * 1.42 + .82) * .08;
    for (const p of puppet.parameters) {
        if (p.id === 'hair' || p.id === 'accessory') approach(p, aim[p.id], dt, 35);
    }
    if (!tray.hidden) $('level').style.transform = 'scaleX(' + unit(aim.mouth_open || voice) + ')';
    return deform();
}
