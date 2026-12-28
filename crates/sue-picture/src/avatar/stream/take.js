// Pausing holds an exact drawing. Only Stop returns to the live motion model.
function takeControls({ fps, frames }) {
    const play = $('takePlay'), end = $('takeStop'), scrub = $('takeScrub'), status = $('takeStatus');
    let active = false, playing = false, requested = false;
    let position = 0, drawn = -1;
    scrub.max = frames.length;
    scrub.disabled = frames.length === 1;

    // Allow 0.1 ms of timestamp rounding at a frame boundary, including the
    // wrap to frame 1. Otherwise even a steady 60 Hz clock can skip frames.
    const frameIndex = () => Math.floor(position + fps * .0001) % frames.length;
    function show(index) {
        scrub.value = index + 1;
        scrub.setAttribute('aria-valuetext', (index + 1) + ' of ' + frames.length);
        $('takeFrame').value = (index + 1) + ' / ' + frames.length;
    }
    function sync() {
        $('takeAction').textContent = playing ? 'Pause' : 'Play';
        const label = (playing ? 'Playing' : active ? 'Paused' : 'Live') + ' / ' + fps + ' fps';
        if (status.textContent !== label) status.textContent = label;
        end.disabled = !active;
        show(frameIndex());
    }
    function setPlaying(on) {
        if (!active) {
            releaseKeys();
            if (mic) stopMic();
        }
        active = true;
        playing = on;
        previous = null;
        sync();
        invalidate();
    }
    function stop() {
        if (!active) return;
        active = playing = false;
        position = 0;
        drawn = -1;
        // Re-sample live controls immediately, without smoothing from the take
        // or treating the change in angle as an impulse to the hair.
        previous = null;
        for (const p of puppet.parameters) p.value = undefined;
        if (document.activeElement === end) play.focus({ preventScroll: true });
        sync();
        invalidate();
    }
    function draw(elapsed) {
        // Keep fractional frames across ticks. The player resets elapsed on
        // source hide, so returning resumes at the same point in the loop.
        if (playing) position = (position + elapsed * fps / 1000) % frames.length;
        const index = frameIndex();
        if (index === drawn) return false;
        drawn = index;
        show(index);
        let level = 0;
        puppet.parameters.forEach((p, i) => {
            sample(p, frames[index][i]);
            if (p.id === 'mouth_open') level = p.value;
        });
        $('level').style.transform = 'scaleX(' + unit(level) + ')';
        return deform();
    }
    function configure(on) {
        if (on === requested) return;
        requested = on;
        if (on) setPlaying(true);
        else stop();
    }
    const toggle = () => setPlaying(!playing);
    play.addEventListener('click', toggle);
    end.addEventListener('click', stop);
    // A deliberate request for new live input takes priority. Already
    // connected tracking can keep receiving samples until Stop.
    $('mic').addEventListener('click', event => { if (event.isTrusted) stop(); });
    $('vtsConnect').addEventListener('click', event => { if (event.isTrusted && !tracking) stop(); });
    scrub.addEventListener('input', () => {
        position = scrub.valueAsNumber - 1;
        setPlaying(false);
    });
    sync();
    return { get active() { return active; }, get paused() { return active && !playing; }, toggle, stop, draw, configure };
}
playback = takeControls(puppet.take);
