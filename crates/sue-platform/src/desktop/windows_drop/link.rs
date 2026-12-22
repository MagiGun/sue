//! Browser image links. Nothing here navigates a page or runs HTML.
//! Only a confirmed HTTPS image gets one request with no ambient credentials.

use std::net::IpAddr;
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ureq::config::{Config, IpFamily};
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use super::{Item, picture};

const MAX_IMAGE: u64 = 128 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct ImageLink(Uri);

impl ImageLink {
    pub(super) fn domain(&self) -> &str {
        self.0.host().unwrap_or_default()
    }

    pub(super) fn fetch(&self) -> Option<Item> {
        let config = Config::builder()
            .https_only(true)
            .ip_family(IpFamily::Ipv4Only)
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(25)))
            .build();
        let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), PublicDns);
        let mut response = agent
            .get(self.0.clone())
            .header("Accept", "image/*")
            .call()
            .ok()?;
        if response.status() != 200 || !response.body().mime_type()?.starts_with("image/") {
            return None;
        }
        picture(
            response
                .body_mut()
                .with_config()
                .limit(MAX_IMAGE)
                .read_to_vec()
                .ok()?,
        )
    }
}

/// Limit the actual addresses the connector uses. A separate preliminary
/// DNS lookup would allow a different result at connection time.
#[derive(Debug)]
struct PublicDns;

impl Resolver for PublicDns {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        if addresses
            .iter()
            .all(|addr| addr.port() == 443 && public(addr.ip()))
        {
            Ok(addresses)
        } else {
            Err(ureq::Error::HostNotFound)
        }
    }
}

fn public(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && !matches!(
            ip.octets(),
            [0 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [192, 0, 0, _]
                | [192, 88, 99, _]
                | [198, 18..=19, ..]
        )
}

/// The URL format can be the enclosing hyperlink. Only consider it
/// when it independently names an image, never as a generic link opener.
pub(super) fn from_url(url: &str, img_src: bool) -> Option<Item> {
    let url = url.trim();
    if let Some(encoded) = url.strip_prefix("data:image/") {
        let (mime, data) = encoded.split_once(',')?;
        if !mime.ends_with(";base64") {
            return None;
        }
        return picture(STANDARD.decode(data).ok()?);
    }
    if url.len() > 8192 || !url.is_ascii() || url.contains(['\\', '#']) {
        return None;
    }
    let uri: Uri = url.parse().ok()?;
    if uri.scheme_str()? != "https" {
        return None;
    }
    let host = uri.host()?;
    let authority = uri.authority()?.as_str();
    if authority != host && authority.strip_suffix(":443") != Some(host) {
        return None;
    }
    let (_, tld) = host.rsplit_once('.')?;
    if host.len() > 253
        || !tld.bytes().all(|c| c.is_ascii_alphabetic())
        || tld.len() < 2
        || matches!(
            tld.to_ascii_lowercase().as_str(),
            "local" | "localhost" | "internal" | "lan" | "home" | "onion" | "arpa"
        )
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return None;
    }
    if !img_src {
        let ext = uri.path().rsplit_once('.')?.1;
        if !matches!(
            ext.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "jxl" | "ico"
        ) {
            return None;
        }
    }
    Some(Item::Ask(ImageLink(uri)))
}

/// Read the literal src of the first img. Ignore SourceURL, href, srcset,
/// data-src, and markup in quoted attributes. Never resolve relative paths.
pub(super) fn from_html(bytes: &[u8]) -> Option<Item> {
    let html = std::str::from_utf8(bytes.split(|b| *b == 0).next()?).ok()?;
    let src = image_src(fragment(html)?)?;
    from_url(&src.replace("&amp;", "&"), true)
}

/// CF_HTML can include an entire page around the user's selection.
/// Its decimal offsets are byte positions from the start of the header.
fn fragment(html: &str) -> Option<&str> {
    let body = html.find('<')?;
    let field = |key: &str| {
        html[..body]
            .split(['\r', '\n'])
            .find_map(|line| line.strip_prefix(key).map(str::trim))
    };
    let start = field("StartFragment:");
    let end = field("EndFragment:");
    if let (Some(first), Some(last)) = (start, end)
        && let (Ok(first), Ok(last)) = (first.parse::<usize>(), last.parse::<usize>())
        && first >= body
        && first < last
        && let Some(selected) = html.get(first..last)
    {
        return Some(selected);
    }
    // Some sources omit the offsets or leave them at -1. Accept both
    // marker spellings, with and without a space before the closing dash.
    let context = &html[body..];
    if let Some((_, marker)) = context.split_once("<!--StartFragment") {
        let after = marker.trim_start().strip_prefix("-->")?;
        let (selected, tail) = after.split_once("<!--EndFragment")?;
        tail.trim_start().strip_prefix("-->")?;
        return Some(selected);
    }
    // Raw HTML is already a fragment. Never widen a malformed selection
    // to a whole document just because we could not interpret its bounds.
    (html[..body].trim().is_empty() && !context.contains("<!--EndFragment")).then_some(context)
}

fn image_src(mut html: &str) -> Option<&str> {
    while let Some((_, after)) = html.split_once('<') {
        html = after;
        if let Some(comment) = html.strip_prefix("!--") {
            html = comment.split_once("-->")?.1;
            continue;
        }
        let name = html.split([' ', '\n', '\t', '\r', '>', '/']).next()?;
        let image = name.eq_ignore_ascii_case("img");
        html = &html[name.len()..];
        loop {
            html = html.trim_start();
            if html.is_empty() || html.starts_with('>') {
                break;
            }
            let key = html.split([' ', '\n', '\t', '\r', '=', '>']).next()?;
            if key.is_empty() {
                return None;
            }
            html = html[key.len()..].trim_start();
            let Some(value) = html.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let attr;
            if let Some(quote @ ('"' | '\'')) = value.chars().next() {
                (attr, html) = value[1..].split_once(quote)?;
            } else {
                attr = value.split([' ', '\n', '\t', '\r', '>']).next()?;
                html = &value[attr.len()..];
            }
            if image && key.eq_ignore_ascii_case("src") {
                return Some(attr);
            }
        }
        if image {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cf_html_uses_the_image_and_never_the_wrapping_link() {
        let html = br#"Version:1.0
SourceURL:https://page.example.org
<html><body><img src="https://page.example.org/logo.png">
<!--StartFragment--><a href="https://page.example.org/gallery"><IMG alt='src="wrong"' data-src="wrong" SRC = 'https://images.example.org/render?id=2&amp;n=1'></a><!--EndFragment-->"#;
        let Some(Item::Ask(link)) = from_html(html) else {
            panic!()
        };
        assert_eq!(link.domain(), "images.example.org");
        assert_eq!(link.0.query(), Some("id=2&n=1"));
        assert!(from_html(br#"<a href="https://example.org/a.png">a</a>"#).is_none());
        assert!(from_url("https://example.org/article", false).is_none());
        assert!(matches!(
            from_url("https://example.org/a.PNG?v=1", false),
            Some(Item::Ask(_))
        ));
    }

    #[test]
    fn cf_html_validates_byte_offsets_and_ignores_context() {
        let header = |start: usize, end: usize| {
            format!("Version:1.0\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\n")
        };
        let before = "<html>絵<img src='https://site.example.org/logo.png'>";
        let selected = "<img src='https://art.example.org/image.png'>";
        let start = header(0, 0).len() + before.len();
        let end = start + selected.len();
        let html = format!("{}{before}{selected}</html>", header(start, end));
        let Some(Item::Ask(link)) = from_html(html.as_bytes()) else {
            panic!()
        };
        assert_eq!(link.domain(), "art.example.org");
        for (first, last) in [
            (0, 0),
            (end, start),
            (start, end + 1000),
            (html.find('絵').unwrap() + 1, end),
        ] {
            let invalid = format!("{}{before}{selected}</html>", header(first, last));
            assert!(from_html(invalid.as_bytes()).is_none());
        }
        let marked = format!(
            "{}{before}<!--StartFragment -->{selected}<!--EndFragment --></html>",
            header(0, 0)
        );
        assert_eq!(fragment(&marked), Some(selected));
        let empty = format!("{before}<!--StartFragment-->caption<!--EndFragment-->{selected}");
        assert!(from_html(empty.as_bytes()).is_none());
    }

    #[test]
    fn data_images_require_raster_bytes() {
        assert!(matches!(
            from_html(br#"<img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==">"#),
            Some(Item::Image("png", _))
        ));
        assert!(from_url("data:image/png;base64,SGVsbG8=", true).is_none());
        assert!(from_url("data:text/html;base64,SGVsbG8=", true).is_none());
    }

    #[test]
    fn rejects_local_or_ambiguous_links_and_non_public_connections() {
        for link in [
            "file:///C:/private.png",
            "http://example.org/p.png",
            "https://example.org:8080/p.png",
            "https://a:b@example.org/p.png",
            "https://example.org@local.lan/a.png",
            "https://127.0.0.1/a.png",
            "https://[::1]/a.png",
            "https://intranet/a.png",
            "https://some.local/a.png",
            "https://example.org\\@host.org/a.png",
            "//example.org/a.png",
            "blob:https://example.org/id",
        ] {
            assert!(from_url(link, true).is_none(), "{link}");
        }
        for address in [
            "0.1.2.3",
            "127.0.0.2",
            "10.7.8.9",
            "169.254.169.254",
            "172.20.0.1",
            "192.168.1.2",
            "192.0.0.1",
            "192.0.2.1",
            "198.18.1.1",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::ffff:127.0.0.1",
            "::1",
        ] {
            assert!(!public(address.parse().unwrap()), "{address}");
        }
        assert!(public("1.1.1.1".parse().unwrap()));
    }
}
