// Separate opt-in on the authenticated socket. Tracking keeps its own
// request ID and timer. Only one item request can be outstanding.
const itemLink = (() => {
    const scan = $('itemScan'), picker = $('itemTarget'), link = $('itemLink');
    const identity = $('itemIdentity'), status = $('itemStatus');
    const labels = ['Idle', 'Talking', 'Blinking', 'Talking and blinking'];
    const mouth = puppet.parameters.find(p => p.id === 'mouth_open');
    const left = puppet.parameters.find(p => p.id === 'blink_l');
    const right = puppet.parameters.find(p => p.id === 'blink_r');
    const timeout = 2500;
    let session = null, pending = null, choices = [], selected = null, active = null;
    let wanted = 0, applied = -1, checkAt = 0, changeAt = 0, wake;

    function update(message) {
        const checking = pending?.kind === 'enable' && !pending.cancelled;
        scan.disabled = !session || !!pending || !!active;
        picker.disabled = !!pending || !!active || !choices.length;
        link.disabled = !active && !checking && (!selected || !!pending);
        link.textContent = active ? 'Stop link' : checking ? 'Cancel' : 'Link item';
        link.setAttribute('aria-pressed', String(!!active));
        $('vtsItem').toggleAttribute('data-active', !!active);
        $('itemState').textContent = active ? (labels[applied] || 'Linking') : checking ? 'Checking' : 'Off';
        if (message) status.textContent = message;
    }
    function clear(message) {
        clearTimeout(wake);
        if (pending) pending.cancelled = true;
        selected = active = null;
        choices = [];
        picker.options.length = 1;
        picker.value = '';
        identity.textContent = '';
        identity.hidden = true;
        update(message);
    }
    function connect(s) {
        session = s;
        clear('Connected. Scan for four-frame folders in the scene.');
    }
    function disconnect() {
        clearTimeout(pending?.timer);
        pending = session = null;
        clear('Disconnected. Connect and scan again to link an item.');
    }
    function request(kind, item, frame) {
        if (!session || session !== tracking || pending || !visible()) return;
        const control = kind === 'frame';
        const data = control ? {
            itemInstanceID: item.instanceID, frame,
            setAnimationPlayState: true, animationPlayState: false
        } : {
            includeAvailableSpots: false, includeAvailableItemFiles: false,
            includeItemInstancesInScene: true,
            ...(item ? { onlyItemsWithInstanceID: item.instanceID } : {})
        };
        const type = control ? 'ItemAnimationControl' : 'ItemList';
        const requestID = 'SueItem' + (++session.serial);
        const job = pending = { requestID, kind, type, item, frame, until: performance.now() + timeout };
        job.timer = setTimeout(() => {
            if (pending !== job) return;
            pending = null;
            if (job.cancelled) return update();
            clear('Item request timed out. Check VTube Studio and scan again.');
        }, timeout);
        try {
            session.ws.send(JSON.stringify({
                apiName: vtsAPI, apiVersion: '1.0', requestID,
                messageType: type + 'Request', data
            }));
        } catch (_) {
            clearTimeout(job.timer);
            pending = null;
            clear('Item request failed. Check the connection and scan again.');
        }
    }

    function candidates(rows) {
        if (!Array.isArray(rows) || rows.length > 512) return null;
        const ids = new Set(), matches = [];
        for (const row of rows) {
            const id = row?.instanceID;
            if (typeof id !== 'string' || !/^[A-Za-z0-9_-]{1,128}$/.test(id) || ids.has(id)) return null;
            ids.add(id);
            if (row.type !== 'AnimationFolder' || row.frameCount !== 4) continue;
            const { fileName, order } = row;
            if (typeof fileName !== 'string' || !fileName.trim() || fileName.length > 256 ||
                /[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/.test(fileName) || !Number.isSafeInteger(order)) continue;
            matches.push({ instanceID: id, fileName, order });
        }
        return matches;
    }
    function receive(s, msg) {
        const job = pending;
        if (s !== session || !job || msg.requestID !== job.requestID) return;
        clearTimeout(job.timer);
        pending = null;
        if (job.cancelled) return update();
        if (performance.now() >= job.until) return clear('Item response arrived too late. Scan again.');
        const { data } = msg;
        if (msg.messageType !== job.type + 'Response' || !data || typeof data !== 'object') {
            return clear('Item request rejected. Check the scene and scan again.');
        }
        if (job.kind === 'frame') {
            if (data.frame !== job.frame || data.animationPlaying !== false ||
                ('itemInstanceID' in data && data.itemInstanceID !== job.item.instanceID)) {
                return clear('VTube Studio did not hold the requested frame. Scan again.');
            }
            applied = job.frame;
            update('Linked. Press T to disconnect or stop the link here.');
            return pump();
        }
        const rows = candidates(data.itemInstancesInScene);
        if (!rows) return clear('Unexpected item list. Check VTube Studio and scan again.');
        if (job.kind === 'scan') {
            choices = rows;
            for (const row of choices) {
                const option = document.createElement('option');
                option.value = row.instanceID;
                option.textContent = row.order + ' / ' + row.fileName + ' / ' + row.instanceID;
                picker.append(option);
            }
            picker.value = '';
            return update(rows.length ? 'Choose the folder you added.' : 'No four-frame folders found. Load yours and scan again.');
        }
        const target = job.item;
        const match = data.itemInstancesInScene.length === 1 && rows.length === 1
            && rows[0].instanceID === target.instanceID && rows[0];
        if (!match || match.fileName !== target.fileName || match.order !== target.order) {
            return clear('The selected item changed or left the scene. Scan again.');
        }
        checkAt = performance.now() + 3000;
        if (job.kind === 'enable') {
            if (!ready) return clear('Wait for the avatar to load and scan again.');
            active = target;
            changeAt = wanted = 0;
            applied = -1;
            update('Linking this item.');
            sample();
        }
        pump();
    }

    // Coalesce changes to the newest displayed pose, including when a take
    // is paused. Never replay an old queue of missed blinks after a stall.
    function pump() {
        clearTimeout(wake);
        if (!active || pending || !visible()) return;
        const now = performance.now();
        if (now >= checkAt) return request('check', active);
        if (wanted !== applied && now >= changeAt) {
            changeAt = now + 50;
            return request('frame', active, wanted);
        }
        const next = wanted === applied ? checkAt : Math.min(checkAt, changeAt);
        wake = setTimeout(pump, Math.max(1, next - now));
    }
    function sample() {
        if (!active) return;
        const eyes = Math.min(left?.value ?? right?.value ?? 0, right?.value ?? left?.value ?? 0);
        const talk = (mouth?.value ?? 0) >= (wanted & 1 ? .18 : .32);
        const blink = eyes >= (wanted & 2 ? .35 : .55);
        const next = Number(talk) + 2 * Number(blink);
        if (wanted === next) return;
        wanted = next;
        pump();
    }

    scan.addEventListener('click', event => {
        if (!event.isTrusted || !session || pending || active || !visible()) return;
        clear('Scanning the current scene.');
        request('scan');
        update();
    });
    picker.addEventListener('change', () => {
        if (pending || active) return;
        selected = choices.find(row => row.instanceID === picker.value);
        identity.hidden = !selected;
        identity.textContent = selected ? 'Order ' + selected.order + ' / ID ' + selected.instanceID : '';
        update(selected ? 'Check the order and instance ID before linking.' : 'Choose the folder you added.');
    });
    link.addEventListener('click', event => {
        if (active || pending?.kind === 'enable') return clear('Link stopped. No more frames will be sent.');
        if (!event.isTrusted || !visible() || !session || pending || !selected || picker.value !== selected.instanceID) return;
        request('enable', selected);
        update('Checking the selected item.');
    });
    return { connect, disconnect, receive, sample };
})();
