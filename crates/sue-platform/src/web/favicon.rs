//! The browser tab follows the same selection as the window icon.

/// Show the selected small SVG in the current browser tab. Call at startup
/// and when the choice changes. Other platforms keep their window icons.
pub fn set_tab_icon(id: &str, svg: &str) {
    #[cfg(target_arch = "wasm32")]
    let _ = update(id, svg);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (id, svg);
}

#[cfg(target_arch = "wasm32")]
fn update(id: &str, svg: &str) -> Option<()> {
    const LINK: &str = "sue-tab-icon";
    let doc = web_sys::window()?.document()?;
    let link = if let Some(link) = doc.get_element_by_id(LINK) {
        link
    } else {
        let link = doc.create_element("link").ok()?;
        link.set_id(LINK);
        link.set_attribute("rel", "icon").ok()?;
        link.set_attribute("type", "image/svg+xml").ok()?;
        link.set_attribute("sizes", "any").ok()?;
        link
    };
    // Keep the original PNG link as a fallback. One extra link suffices
    // across changes, undo and redo. No files, object URLs or fetches.
    link.set_attribute("href", &data_uri(svg)).ok()?;
    link.set_attribute("data-sue-icon", id).ok()?;
    if link.parent_element().is_none() {
        let head = doc.query_selector("head").ok()??;
        head.append_child(&link).ok()?;
    }
    Some(())
}

// Encode directly from UTF-8 so only the finished URL crosses into JS.
// In particular, a color or a local paint reference can contain '#'.
#[cfg(any(target_arch = "wasm32", test))]
fn data_uri(svg: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut uri = String::with_capacity(24 + svg.len() * 2);
    uri.push_str("data:image/svg+xml,");
    for byte in svg.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            uri.push(char::from(byte));
        } else {
            uri.push('%');
            uri.push(char::from(HEX[usize::from(byte >> 4)]));
            uri.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_fragment_references_and_utf8_survive_the_data_url() {
        assert_eq!(
            data_uri("<svg fill=\"url(#ink)\">50% + 雨</svg>"),
            "data:image/svg+xml,%3Csvg%20fill%3D%22url%28%23ink%29%22%3E50%25%20%2B%20%E9%9B%A8%3C%2Fsvg%3E"
        );
    }
}
