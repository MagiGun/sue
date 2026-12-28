// The only live input is an optional local level meter. Nothing connects
// to the speakers, a recorder, storage or the network.
let mic = null;
const audioContext = window.AudioContext || window.webkitAudioContext;
const micMessages = {
    off: 'Mic off. Audio stays local and is never recorded. Hold Space to talk without a mic.',
    waiting: 'Waiting for permission. You can cancel at any time.',
    live: 'Local level only. Nothing is recorded or sent. Press X to stop.',
    blocked: 'Mic blocked or unavailable. Hold the button or Space to talk.',
    lost: 'Mic disconnected. Hold the button or Space to talk.',
    hidden: 'Mic stopped while hidden. Enable it again to use it.'
};
function micStatus(mode) {
    $('mic').textContent = mode === 'live' ? 'Stop mic' : mode === 'waiting' ? 'Cancel' : 'Enable mic';
    $('mic').setAttribute('aria-pressed', String(!!mic));
    $('micStatus').textContent = $('mic').disabled ? labels.unbound : micMessages[mode];
    $('sensitivity').hidden = mode !== 'live';
}

function releaseStream(stream) {
    for (const track of stream.getTracks()) track.stop();
}
function stopMic(reason = 'off') {
    const old = mic;
    mic = null;
    if (old) {
        if (old.stream) releaseStream(old.stream);
        old.source?.disconnect();
        old.analyser?.disconnect();
        if (old.context.state !== 'closed') old.context.close().catch(() => {});
    }
    micStatus(reason);
}

async function clickMic(event) {
    if (mic) return stopMic();
    if (!event.isTrusted || !visible()) return;
    if (!window.isSecureContext || !audioContext || !navigator.mediaDevices?.getUserMedia) {
        return micStatus('blocked');
    }
    let request;
    try {
        // Start both requests inside the user's click. A late grant must
        // never revive a cancelled session or take over a newer one.
        const context = new audioContext();
        mic = request = { context };
        micStatus('waiting');
        const granted = navigator.mediaDevices.getUserMedia({ audio: true, video: false }).then(stream => {
            if (mic !== request || !visible()) {
                releaseStream(stream);
                if (mic === request) stopMic('hidden');
                return;
            }
            request.stream = stream;
            for (const track of stream.getTracks()) {
                track.addEventListener('ended', () => {
                    if (mic === request) stopMic('lost');
                }, { once: true });
            }
        });
        await Promise.all([granted, context.resume()]);
        if (mic !== request) return;
        if (!visible()) return stopMic('hidden');
        if (context.state !== 'running' || request.stream.active === false) return stopMic('lost');
        request.source = context.createMediaStreamSource(request.stream);
        request.analyser = context.createAnalyser();
        request.analyser.fftSize = 1024;
        request.wave = new Uint8Array(request.analyser.fftSize);
        request.source.connect(request.analyser);
        context.addEventListener('statechange', () => {
            if (mic === request && context.state !== 'running') stopMic('lost');
        });
        micStatus('live');
    } catch (_) {
        if (mic === request || !request) stopMic('blocked');
    }
}

function microphoneLevel() {
    if (!mic?.wave) return 0;
    const data = mic.wave;
    mic.analyser.getByteTimeDomainData(data);
    let sum = 0, squares = 0;
    for (let i = 0; i < data.length; i++) {
        const x = (data[i] - 128) / 128;
        sum += x;
        squares += x * x;
    }
    const rms = Math.sqrt(Math.max(0, squares / data.length - (sum / data.length) ** 2));
    const db = 20 * Math.log10(Math.max(1e-6, rms * settings.gain));
    return unit((db + 47) / 32);
}
