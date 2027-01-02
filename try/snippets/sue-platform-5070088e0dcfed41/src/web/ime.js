// One temporary input method for the canvas. The browser never receives
// existing field contents, document selection or an editable document.
let canvas, send, editor, gesture;
const marker = "\u200b";
const keys = new Set([
    "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End",
    "PageUp", "PageDown", "Enter", "Tab", "Backspace", "Delete", "Escape",
]);

export function imeOwnsFocus() {
    return !!editor && document.activeElement === editor.node && document.hasFocus();
}

export function imeTarget(event) {
    // Leave other native editing controls (including browser file inputs)
    // alone while the canvas is not the keyboard target.
    const node = event.target;
    return node instanceof HTMLInputElement || node instanceof HTMLTextAreaElement ||
           node?.isContentEditable === true;
}

// Some Android keyboards stop sending delete events at an empty boundary.
// Two invisible guards allow deletion either way without exposing any of
// the user's prior text or retaining the previous insertion in the page.
function clear(node) {
    node.value = marker + marker;
    node.setSelectionRange(1, 1);
}

function value(node) {
    const text = node.value;
    return text.slice(text.startsWith(marker) ? 1 : 0,
                      text.endsWith(marker) ? -1 : undefined);
}

function close(restore, notify) {
    if (!editor) return;
    const { node, composing } = editor;
    const ours = imeOwnsFocus();
    editor.candidate = undefined;
    if (editor.tail) editor.tail.text = "";
    editor = undefined;
    if (notify && composing) send("commit", "", 0);
    node.value = "";
    node.remove();
    if (restore && ours && document.activeElement === document.body && !document.hidden) {
        canvas.focus({ preventScroll: true });
    }
    if (notify) send("blur", "", 0);
}

function mods(e) {
    return (e.ctrlKey ? 1 : 0) | (e.metaKey ? 2 : 0) |
           (e.shiftKey ? 4 : 0) | (e.altKey ? 8 : 0) | (e.repeat ? 16 : 0);
}

function edit(type) {
    switch (type) {
        case "insertLineBreak": case "insertParagraph": return ["Enter", 0];
        case "deleteContentBackward": return ["Backspace", 0];
        case "deleteContentForward": return ["Delete", 0];
        case "deleteWordBackward": return ["Backspace", 1];
        case "deleteWordForward": return ["Delete", 1];
        case "historyUndo": return ["Z", 1];
        case "historyRedo": return ["Z", 5];
    }
}

// Keydown, beforeinput and input may describe the same edit. Only claim
// keydown for navigation/commands. Printable keys always use native input.
function listen(state) {
    const { node } = state;
    const on = (kind, action) => node.addEventListener(kind, e => {
        if (editor === state && imeOwnsFocus() && !e.defaultPrevented) action(e);
    });
    const guard = (kind, text = "") => {
        const token = { kind, text };
        state.tail = token;
        setTimeout(() => {
            if (state.tail === token) state.tail = undefined;
            token.text = "";
        }, 0);
    };
    const update = text => {
        state.composing = true;
        if (state.candidate === text) return;
        state.candidate = text;
        send("preedit", text, 0);
    };
    const commit = text => {
        state.composing = false;
        state.candidate = undefined;
        send("commit", text, 0);
        guard("commit", text);
        clear(node);
    };
    on("compositionstart", () => {
        state.tail = undefined;
        state.candidate = undefined;
        state.composing = true;
    });
    on("compositionupdate", e => update(e.data ?? value(node)));
    on("compositionend", e => {
        if (state.composing) commit(e.data ?? value(node));
    });

    on("keydown", e => {
        // Process/229 and dead keys belong to the input method.
        if (state.composing || e.isComposing || e.keyCode === 229) return;
        state.tail = undefined;
        const command = (e.ctrlKey || e.metaKey) && !e.altKey;
        const key = command ? e.key.toUpperCase() : "";
        if (key === "C" || key === "X") {
            e.preventDefault();
            send(key === "C" ? "copy" : "cut", "", 0);
            return;
        }
        if (!keys.has(e.key) && !["A", "Z", "Y"].includes(key)) return;
        e.preventDefault();
        const action = keys.has(e.key) ? e.key : key;
        send("key", action, mods(e));
        guard(action);
        if (action === "Escape") close(true, true);
    });

    for (const kind of ["copy", "cut"]) {
        on(kind, e => {
            e.preventDefault();
            if (!state.composing) send(kind, "", 0);
        });
    }
    on("paste", e => {
        // A captured image paste is handled before this point by the
        // existing page listener. Never ask for clipboard permissions here.
        e.preventDefault();
        const text = e.clipboardData?.getData("text/plain");
        if (!text) return;
        if (state.composing) commit(state.candidate ?? "");
        send("paste", text.replace(/\r\n?/g, "\n"), 0);
        guard("paste");
        clear(node);
    });

    on("beforeinput", e => {
        if (state.composing || e.isComposing || !e.cancelable) return;
        const command = edit(e.inputType);
        if (!command) return;
        e.preventDefault();
        if (state.tail?.kind !== command[0]) {
            send("key", ...command);
            guard(command[0]);
        }
    });
    on("input", e => {
        let type = e.inputType;
        if (!type && node.value === marker && !state.composing && !e.isComposing) {
            type = node.selectionStart === 0 ? "deleteContentBackward" : "deleteContentForward";
        }
        const text = e.data ?? value(node);
        // Chromium can expose an empty inputType for the final notification.
        // Suppress only the exact candidate in this same event turn.
        if (state.tail?.kind === "commit" &&
            (type === "insertFromComposition" || type === "insertCompositionText" ||
             ((!type || type === "insertText") && text === state.tail.text))) {
            clear(node);
            return;
        }
        if (state.composing || e.isComposing) {
            // Wait for compositionend, even if the last native input has
            // already dropped its isComposing flag.
            if (e.isComposing || type === "insertCompositionText") update(text);
            return;
        }
        const command = edit(type);
        if (command) {
            if (state.tail?.kind !== command[0]) send("key", ...command);
        } else if (type === "insertFromPaste") {
            if (state.tail?.kind !== "paste") send("paste", text.replace(/\r\n?/g, "\n"), 0);
        } else if (type === "insertFromComposition" || type === "insertCompositionText") {
            if (text) commit(text);
        } else if (text && !type?.startsWith("delete")) {
            if (text === "\n" || text === "\r\n") send("key", "Enter", 0);
            else send("text", text, 0);
        }
        clear(node);
    });
    node.addEventListener("blur", e => {
        if (editor !== state) return;
        // winit focuses the canvas on every pointer down. Let it decide
        // the next widget, including a tap in the same field.
        if (e.relatedTarget === canvas || gesture) {
            if (state.composing) send("commit", "", 0);
            close(false, false);
        } else {
            close(false, true);
        }
    });
}

function position(node, x, y) {
    node.style.left = Math.max(0, Math.min(x, innerWidth - 2)) + "px";
    node.style.top = Math.max(0, Math.min(y, innerHeight - 20)) + "px";
}

function start(password, x, y) {
    if (document.activeElement !== canvas || !document.hasFocus() || document.hidden) return;
    const node = document.createElement(password ? "input" : "textarea");
    if (password) node.type = "password";
    node.id = "sue-ime";
    node.tabIndex = -1;
    node.spellcheck = false;
    node.setAttribute("autocorrect", "off");
    node.setAttribute("autocapitalize", "none");
    node.setAttribute("autocomplete", "off");
    node.setAttribute("aria-label", canvas.getAttribute("aria-label") || "Sue");
    node.style.cssText = "position:fixed;width:2px;height:18px;margin:0;padding:0;border:0;" +
        "font:16px sans-serif;opacity:0.001;overflow:hidden;resize:none;pointer-events:none;" +
        "color:transparent;background:transparent;caret-color:transparent;user-select:text";
    position(node, x, y);
    editor = { node, password, composing: false };
    listen(editor);
    clear(node);
    document.body.appendChild(node);
    node.focus({ preventScroll: true });
    if (!imeOwnsFocus()) close(false, false);
}

export function imeUpdate(flags, left, top, right, bottom, x, y) {
    const tapped = gesture?.claimed ? gesture : undefined;
    if (tapped) gesture = undefined;
    if (!(flags & 1)) {
        close(true, false);
        return;
    }
    const password = !!(flags & 4);
    if (editor && (flags & 2 || editor.password !== password)) close(true, false);
    if (!editor && !tapped) return;
    const rect = canvas.getBoundingClientRect();
    if (editor) {
        if ((flags & 8) && editor.composing) {
            // A new selection interrupts the candidate. Discard its DOM
            // state and suppress any late composition events.
            close(true, false);
            return;
        }
        position(editor.node, rect.left + x, rect.top + y);
        return;
    }
    const px = tapped.x - rect.left;
    const py = tapped.y - rect.top;
    if (px >= left && px <= right && py >= top && py <= bottom) {
        start(password, rect.left + x, rect.top + y);
    }
}

export function imeTap() {
    if (!gesture?.released || gesture.claimed) return false;
    gesture.claimed = true;
    return true;
}

export function installIme(callback) {
    if (canvas) return false;
    canvas = document.getElementById("sue");
    if (!canvas) return false;
    send = callback;
    window.addEventListener("pointerdown", e => {
        gesture = undefined;
        if (e.target !== canvas || !e.isTrusted || !e.isPrimary ||
            e.pointerType !== "touch" || e.button !== 0) return;
        gesture = { id: e.pointerId, x: e.clientX, y: e.clientY };
    }, true);
    const dragged = e => Math.hypot(e.clientX - gesture.x, e.clientY - gesture.y) > 10;
    window.addEventListener("pointermove", e => {
        if (gesture && gesture.id === e.pointerId && dragged(e)) gesture = undefined;
    }, true);
    window.addEventListener("pointercancel", () => { gesture = undefined; }, true);
    window.addEventListener("pointerup", e => {
        if (!gesture || !e.isTrusted || e.target !== canvas || gesture.id !== e.pointerId || dragged(e)) {
            gesture = undefined;
            return;
        }
        gesture.released = true;
        gesture.x = e.clientX;
        gesture.y = e.clientY;
        const released = gesture;
        // Never turn an unrelated redraw into a delayed keyboard request.
        setTimeout(() => { if (gesture === released) gesture = undefined; }, 0);
    }, true);
    canvas.addEventListener("touchend", e => {
        if (imeOwnsFocus() && !e.touches.length && e.cancelable) e.preventDefault();
    }, { passive: false });
    const leave = () => {
        gesture = undefined;
        close(false, true);
    };
    window.addEventListener("blur", leave);
    window.addEventListener("pagehide", leave);
    document.addEventListener("visibilitychange", () => { if (document.hidden) leave(); });
    return true;
}
