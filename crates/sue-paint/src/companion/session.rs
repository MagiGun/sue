//! Fill a trusted, fixed template on the studio side. Only plain
//! text and quoted attributes are substitution sites. No user content.
use super::Host;

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace(char::from(39), "&#39;")
}

pub(super) fn page() -> String {
    let markup = include_str!("remote.html");
    let mut page = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some((head, tail)) = rest.split_once("{{") {
        page.push_str(head);
        let Some((name, after)) = tail.split_once("}}") else {
            rest = tail;
            break;
        };
        if name == "tool-labels" {
            // Only built-in tools, in the exact order used by pad_readout.
            for tool in super::Tool::ALL {
                page.push_str("<option value=\"");
                page.push_str(&escaped(tool.id()));
                page.push_str("\">");
                page.push_str(&escaped(&tool.label()));
                page.push_str("</option>");
            }
            rest = after;
            continue;
        }
        let translation = match name {
            "title" => tr!("companion-pad-title"),
            "enter-code" => tr!("companion-pad-enter-code"),
            "code" => tr!("companion-pad-code"),
            "pair" => tr!("companion-pad-pair"),
            "pairing" => tr!("companion-pad-pairing"),
            "pair-error" => tr!("companion-pad-pair-error"),
            "approve" => tr!("companion-pad-approve"),
            "compare" => tr!("companion-pad-compare"),
            "cancel" => tr!("companion-pad-cancel"),
            "interrupted" => tr!("companion-pad-interrupted"),
            "uncertain" => tr!("companion-pad-uncertain"),
            "retry" => tr!("companion-pad-retry"),
            "ended" => tr!("companion-pad-ended"),
            "unreachable" => tr!("companion-pad-unreachable"),
            "rate" => tr!("companion-pad-rate"),
            "busy" => tr!("companion-pad-busy"),
            "connected" => tr!("companion-pad-connected"),
            "leave" => tr!("companion-pad-leave"),
            "disconnect" => tr!("companion-pad-disconnect"),
            "sending" => tr!("companion-pad-sending"),
            "changed" => tr!("companion-pad-changed"),
            "unchanged" => tr!("companion-pad-unchanged"),
            "blocked" => tr!("companion-pad-blocked"),
            "expired" => tr!("companion-pad-expired"),
            "unknown" => tr!("companion-pad-unknown"),
            "stale" => tr!("companion-pad-stale"),
            "no-timeline" => tr!("companion-pad-no-timeline"),
            "main-color" => tr!("main-color"),
            "sub-color" => tr!("sub-color"),
            "transparent" => tr!("transparent-color"),
            "locked" => tr!("graph-locked"),
            "frame" => tr!("frame"),
            "start" => tr!("play"),
            "stop" => tr!("stop"),
            "px" => tr!("px"),
            "undo" => tr!("companion-pad-undo"),
            "redo" => tr!("companion-pad-redo"),
            "tools" => tr!("companion-pad-tools"),
            "pen" => tr!("companion-pad-pen"),
            "pencil" => tr!("companion-pad-pencil"),
            "brush" => tr!("companion-pad-brush"),
            "eraser" => tr!("companion-pad-eraser"),
            "blend" => tr!("companion-pad-blend"),
            "fill" => tr!("companion-pad-fill"),
            "size" => tr!("companion-pad-size"),
            "size-down" => tr!("companion-pad-size-down"),
            "size-up" => tr!("companion-pad-size-up"),
            "color" => tr!("companion-pad-color"),
            "close" => tr!("companion-pad-close"),
            "wheel" => tr!("companion-pad-wheel"),
            "adjust" => tr!("companion-pad-adjust"),
            "value" => tr!("companion-pad-value"),
            "swatches" => tr!("companion-pad-swatches"),
            "recent" => tr!("companion-pad-recent"),
            "send-color" => tr!("companion-pad-send-color"),
            "view" => tr!("companion-pad-view"),
            "zoom-out" => tr!("companion-pad-zoom-out"),
            "zoom-in" => tr!("companion-pad-zoom-in"),
            "fit" => tr!("companion-pad-fit"),
            "flip" => tr!("companion-pad-flip"),
            "animation" => tr!("companion-pad-animation"),
            "previous" => tr!("companion-pad-previous"),
            "next" => tr!("companion-pad-next"),
            _ => String::new(),
        };
        page.push_str(&escaped(&translation));
        rest = after;
    }
    page.push_str(rest);
    page
}

pub(super) fn peer(peer: String) -> String {
    if cfg!(target_arch = "wasm32") {
        tr!("companion-web-peer")
    } else {
        peer
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) fn open(host: &Host) -> bool {
    host.open()
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn open(_host: &Host) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn companion_markup_is_localized_and_escaped() {
        let text = super::page();
        assert!(text.len() < 256 * 1024);
        assert!(text.contains("Sue Remote"));
        assert_eq!(
            text.matches("<option value=").count(),
            super::super::Tool::ALL.len()
        );
        assert!(text.contains("X-Sue-Serial"));
        assert!(!text.contains("data-last") && !text.contains("Last sent"));
        assert!(!text.contains("{{") && !text.contains("companion-pad-"));
        assert_eq!(super::escaped("&<>\"'"), "&amp;&lt;&gt;&quot;&#39;");
    }
}
