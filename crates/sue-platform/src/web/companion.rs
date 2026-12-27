//! An opt-in shortcut pad in another tab of this browser. No listener at
//! startup, network, document data or application objects in the popup.
//! A random invitation channel handles pairing only. An approved controller
//! has a separate channel with its own ticket, sequence and short tap life.

#[path = "../companion/feedback.rs"]
mod feedback;
use crate::time::Instant;
use feedback::Display;
pub use feedback::{Readout, ResultCode, Tap};
use js_sys::{Array, JsString};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{Blob, BlobPropertyBag, BroadcastChannel, MessageEvent, Url};

const INVITE: Duration = Duration::from_secs(300);
const APPROVAL: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(600);
const TAP: Duration = Duration::from_secs(1);
const SLOT: &str = "<!-- local-slot -->";

/// The browser never enumerates or binds network addresses.
#[must_use]
pub fn addresses() -> Vec<Ipv4Addr> {
    Vec::new()
}

/// The peer label is a short tab identifier. Only the four-digit check
/// shown on both screens can approve a pending request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Ready for a new pairing request.
    Waiting,
    /// Waiting for the user to compare the checks.
    Pending { peer: String, check: String },
    /// One controller has been approved.
    Connected { peer: String },
    /// The invitation and active controller have been revoked.
    Stopped,
}

// Sue applets are Send. Browser objects and their closures live only on
// the page's UI thread. No JS object, ticket or callback crosses threads.
thread_local! {
    static PADS: RefCell<BTreeMap<u128, Pad>> = const { RefCell::new(BTreeMap::new()) };
}

fn with_pad<T>(id: u128, work: impl FnOnce(&mut Pad, Instant) -> T) -> Option<T> {
    PADS.with(|pads| {
        let mut pads = pads.borrow_mut();
        let pad = pads.get_mut(&id)?;
        let now = Instant::now();
        if now >= pad.stop_at {
            pad.stop();
        } else if now >= pad.deadline && pad.client.as_ref().is_none_or(|c| !c.approved) {
            pad.reset(now);
        }
        (!pad.url.is_empty()).then(|| work(pad, now))
    })
}

/// Owns a single local invitation until dropped or idle.
pub struct Host(u128);

impl Host {
    /// Prepare a private page, without opening a tab. The address parameter
    /// is for API compatibility only. No network interface is used.
    ///
    /// # Errors
    /// Invalid or oversized page, unavailable randomness or browser APIs.
    pub fn start(_ip: Ipv4Addr, page: &str) -> io::Result<Self> {
        if page.len() > 256 * 1024 || page.matches(SLOT).count() != 1 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let id = random()?;
        let pad = Pad::new(id, page)?;
        PADS.with(|pads| {
            if let std::collections::btree_map::Entry::Vacant(slot) = pads.borrow_mut().entry(id) {
                slot.insert(pad);
                Ok(Self(id))
            } else {
                Err(io::ErrorKind::AlreadyExists.into())
            }
        })
    }

    /// Open from a user gesture. A new browsing context first loads a
    /// blank page, so clear its opener before the Blob navigation runs.
    #[must_use]
    pub fn open(&self) -> bool {
        let Some(url) = with_pad(self.0, |p, _| format!("{}#{}", p.url, p.code)) else {
            return false;
        };
        let Some(window) = web_sys::window() else {
            return false;
        };
        let Ok(Some(popup)) = window.open_with_url_and_target_and_features(
            &url,
            "_blank",
            "popup,width=390,height=750,resizable=yes",
        ) else {
            return false;
        };
        if popup.set_opener(&JsValue::NULL).is_err() {
            let _ = popup.close();
            return false;
        }
        true
    }

    /// Browser-local Blob URL without the pairing code or ticket.
    #[must_use]
    pub fn url(&self) -> String {
        with_pad(self.0, |pad, _| pad.url.clone()).unwrap_or_default()
    }

    /// Six digits, or empty when stopped.
    #[must_use]
    pub fn code(&self) -> String {
        with_pad(self.0, |pad, _| pad.code.clone()).unwrap_or_default()
    }

    /// Current state, accounting for elapsed time even in background tabs.
    #[must_use]
    pub fn status(&self) -> Status {
        with_pad(self.0, |pad, _| match &pad.client {
            None => Status::Waiting,
            Some(c) if c.approved => Status::Connected {
                peer: c.peer.clone(),
            },
            Some(c) => Status::Pending {
                peer: c.peer.clone(),
                check: c.check.clone(),
            },
        })
        .unwrap_or(Status::Stopped)
    }

    /// A late click must never approve a replacement tab.
    pub fn allow(&self, expected_check: &str) {
        with_pad(self.0, |pad, now| {
            if let Some(c) = &mut pad.client
                && !c.approved
                && c.check == expected_check
            {
                c.approved = true;
                pad.stop_at = now + IDLE;
            }
        });
    }

    /// Disconnect, discard unconsumed taps and replace the invitation.
    pub fn reject(&self) {
        with_pad(self.0, |pad, now| {
            pad.reset(now);
            pad.stop_at = now + IDLE;
        });
    }

    /// Only consuming a fresh command, not polling, extends an approved session.
    #[must_use]
    pub fn pop(&self) -> Option<Tap> {
        with_pad(self.0, |pad, now| {
            let client = pad.client.as_mut()?;
            let (expires, sent, tap) = client.queued.take()?;
            // Some browser monotonic clocks pause during system sleep.
            if pad.document.hidden()
                || now >= expires
                || fresh(sent, pad.visible_since, wall_ms()).is_none()
            {
                client.finish(now, tap, ResultCode::Expired);
                return None;
            }
            pad.stop_at = now + IDLE;
            Some(tap)
        })?
    }

    /// Publish the current readout and answer a tap only after dispatch.
    pub fn publish(&self, data: Readout, completed: Option<(Tap, ResultCode)>) {
        with_pad(self.0, |pad, now| {
            if let Some(client) = pad.client.as_mut().filter(|c| c.approved) {
                if completed
                    .as_ref()
                    .is_some_and(|(tap, _)| !Arc::ptr_eq(&client.session, &tap.session))
                {
                    return;
                }
                if !pad.document.hidden() {
                    client.display.update(now, data);
                }
                if let Some((tap, result)) = completed {
                    client.finish(now, tap, result);
                }
            }
        });
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        PADS.with(|pads| pads.borrow_mut().remove(&self.0));
    }
}

type Handler = Closure<dyn FnMut(MessageEvent)>;

struct Pad {
    name: String,
    blob: Blob,
    url: String,
    code: String,
    checks: BTreeSet<String>,
    attempts: VecDeque<Instant>,
    deadline: Instant,
    stop_at: Instant,
    client: Option<Client>,
    lobby: BroadcastChannel,
    timer: i32,
    _tick: Closure<dyn FnMut()>,
    document: web_sys::Document,
    visible_since: u64,
    visibility: Closure<dyn FnMut()>,
    _pair: Handler,
    control: Handler,
}

struct Client {
    peer: String,
    ticket: String,
    check: String,
    approved: bool,
    last: u32,
    channel: BroadcastChannel,
    sends: VecDeque<Instant>,
    queued: Option<(Instant, u64, Tap)>,
    display: Display,
    session: Arc<()>,
}

impl Client {
    fn finish(&self, now: Instant, tap: Tap, result: ResultCode) {
        answer(
            &self.channel,
            tap.serial,
            200,
            self.display.response(now, true, Some(result)),
        );
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.channel.set_onmessage(None);
        let _ = self.channel.post_message(&JsValue::from_str("closed"));
        self.channel.close();
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        self.stop();
    }
}

fn unsupported(_: JsValue) -> io::Error {
    io::ErrorKind::Unsupported.into()
}

impl Pad {
    fn new(id: u128, page: &str) -> io::Result<Self> {
        let window = web_sys::window().ok_or(io::ErrorKind::Unsupported)?;
        let document = window.document().ok_or(io::ErrorKind::Unsupported)?;
        let name = format!("sue-pad-{id:032x}");
        let code = digits(6, |_| true)?;
        let html = page.replace(SLOT, &ADAPTER.replace("__CHANNEL__", &name));
        // Even an accidental fallback to the phone transport must stay local.
        let html = html.replacen(
            "<title>",
            concat!(
                r#"<meta http-equiv="Content-Security-Policy" "#,
                r#"content="connect-src 'none'; form-action 'none'; base-uri 'none'">"#,
                "<title>"
            ),
            1,
        );
        let options = BlobPropertyBag::new();
        options.set_type("text/html;charset=utf-8");
        let parts = Array::of1(&JsValue::from_str(&html));
        let blob =
            Blob::new_with_str_sequence_and_options(&parts, &options).map_err(unsupported)?;
        let lobby = BroadcastChannel::new(&name).map_err(unsupported)?;
        let pair = handler(id, true);
        let control = handler(id, false);
        let tick = Closure::<dyn FnMut()>::new(move || {
            with_pad(id, |_, _| ());
        });
        let timer = window
            .set_interval_with_callback_and_timeout_and_arguments_0(
                tick.as_ref().unchecked_ref(),
                5000,
            )
            .map_err(|error| {
                lobby.close();
                unsupported(error)
            })?;
        let url = Url::create_object_url_with_blob(&blob).map_err(|error| {
            window.clear_interval_with_handle(timer);
            lobby.close();
            unsupported(error)
        })?;
        lobby.set_onmessage(Some(pair.as_ref().unchecked_ref()));
        let now = Instant::now();
        let visibility = Closure::<dyn FnMut()>::new(move || {
            with_pad(id, |pad, now| {
                // The browser can suspend both the render loop and message
                // delivery. Never replay a command from before a tab switch.
                pad.visible_since = wall_ms();
                if let Some(c) = &mut pad.client {
                    c.display = Display::default();
                    if let Some((_, _, tap)) = c.queued.take() {
                        c.finish(now, tap, ResultCode::Expired);
                    }
                }
            });
        });
        let pad = Self {
            document,
            visible_since: wall_ms(),
            visibility,
            name,
            blob,
            url,
            code,
            checks: BTreeSet::new(),
            attempts: VecDeque::new(),
            deadline: now + INVITE,
            stop_at: now + IDLE,
            client: None,
            lobby,
            timer,
            _tick: tick,
            _pair: pair,
            control,
        };
        pad.document
            .add_event_listener_with_callback(
                "visibilitychange",
                pad.visibility.as_ref().unchecked_ref(),
            )
            .map_err(unsupported)?;
        Ok(pad)
    }

    fn stop(&mut self) {
        if self.url.is_empty() {
            return;
        }
        self.client = None;
        let _ = self.document.remove_event_listener_with_callback(
            "visibilitychange",
            self.visibility.as_ref().unchecked_ref(),
        );
        self.lobby.set_onmessage(None);
        self.lobby.close();
        if let Some(window) = web_sys::window() {
            window.clear_interval_with_handle(self.timer);
        }
        let _ = Url::revoke_object_url(&self.url);
        self.url.clear();
        self.code.clear();
    }

    fn reset(&mut self, now: Instant) {
        if self.url.is_empty() {
            return;
        }
        self.client = None;
        let Ok(code) = digits(6, |v| v != self.code) else {
            return self.stop();
        };
        let Ok(url) = Url::create_object_url_with_blob(&self.blob) else {
            return self.stop();
        };
        let _ = Url::revoke_object_url(&self.url);
        self.url = url;
        self.code = code;
        self.deadline = now + INVITE;
    }

    fn pair(&mut self, r: Request<'_>, now: Instant) {
        if r.path != "/pair" || !token(r.body) || !decimal(r.token, 6) {
            return;
        }
        // The reply goes only to this pad's random return address. Never
        // announce a ticket or a control on the invitation channel.
        let Ok(reply) = BroadcastChannel::new(&format!("{}.reply.{}", self.name, r.body)) else {
            return;
        };
        if self.client.is_some() {
            answer(&reply, r.serial, 403, Value::Null);
        } else if !admit(&mut self.attempts, now, 6, Duration::from_secs(30)) {
            answer(&reply, r.serial, 429, Value::Null);
        } else if self.code != r.token
            || wall_ms().checked_sub(r.sent).is_none_or(|age| age >= 4500)
        {
            answer(&reply, r.serial, 403, Value::Null);
        } else if let Ok(client) = self.invite(&r) {
            let data = json!({"ticket": client.ticket, "check": client.check});
            if answer(&reply, r.serial, 200, data) {
                self.client = Some(client);
                self.deadline = now + APPROVAL;
            }
        } else {
            answer(&reply, r.serial, 403, Value::Null);
            self.stop();
        }
        reply.close();
    }

    fn invite(&mut self, r: &Request<'_>) -> io::Result<Client> {
        let ticket = format!("{:032x}", random()?);
        let check = digits(4, |v| !self.checks.contains(v))?;
        self.checks.insert(check.clone());
        let channel = BroadcastChannel::new(&format!("{}.control.{ticket}", self.name))
            .map_err(unsupported)?;
        channel.set_onmessage(Some(self.control.as_ref().unchecked_ref()));
        Ok(Client {
            peer: r.body[..8].to_ascii_uppercase(),
            ticket,
            check,
            approved: false,
            last: r.serial,
            channel,
            sends: VecDeque::new(),
            queued: None,
            display: Display::default(),
            session: Arc::new(()),
        })
    }

    fn control(&mut self, r: Request<'_>, now: Instant) {
        let Some(c) = &mut self.client else {
            return;
        };
        if c.ticket != r.token || r.serial <= c.last {
            return;
        }
        c.last = r.serial;
        let status = match r.path {
            "/state" if r.body.is_empty() => {
                answer(
                    &c.channel,
                    r.serial,
                    200,
                    c.display.response(now, c.approved, None),
                );
                return;
            }
            "/leave" if r.body.is_empty() => {
                answer(&c.channel, r.serial, 204, Value::Null);
                return self.reset(now);
            }
            "/send" if c.approved && command(r.body) => {
                // A background tab may take seconds to dispatch the event.
                // Account for that delay before starting the local queue clock.
                if !self.document.hidden()
                    && let Some(remaining) = fresh(r.sent, self.visible_since, wall_ms())
                {
                    if c.queued.is_some() || !admit(&mut c.sends, now, 24, Duration::from_secs(1)) {
                        429
                    } else {
                        let tap = Tap {
                            serial: r.serial,
                            word: r.body.to_owned(),
                            session: Arc::clone(&c.session),
                        };
                        c.queued = Some((now + remaining, r.sent, tap));
                        return;
                    }
                } else {
                    let expired = c.display.response(now, true, Some(ResultCode::Expired));
                    answer(&c.channel, r.serial, 200, expired);
                    return;
                }
            }
            _ => 403,
        };
        answer(&c.channel, r.serial, status, Value::Null);
    }
}

fn fresh(sent: u64, visible_since: u64, now: u64) -> Option<Duration> {
    if sent <= visible_since {
        return None;
    }
    lifetime(sent, now)
}

fn wall_ms() -> u64 {
    js_sys::Date::now() as u64
}

fn lifetime(sent: u64, wall: u64) -> Option<Duration> {
    let age = Duration::from_millis(wall.checked_sub(sent)?);
    TAP.checked_sub(age).filter(|left| !left.is_zero())
}

fn handler(id: u128, lobby: bool) -> Handler {
    Handler::new(move |event: MessageEvent| {
        // Reject nonstrings and oversized packets before copying to wasm.
        let Ok(text) = event.data().dyn_into::<JsString>() else {
            return;
        };
        if text.length() > 128 {
            return;
        }
        let text = String::from(text);
        let Some(request) = Request::parse(&text) else {
            return;
        };
        with_pad(id, |pad, now| {
            if lobby {
                pad.pair(request, now);
            } else {
                pad.control(request, now);
            }
        });
    })
}

struct Request<'a> {
    serial: u32,
    sent: u64,
    path: &'a str,
    token: &'a str,
    body: &'a str,
}

impl<'a> Request<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let mut fields = text.split('|');
        let packet = Self {
            serial: fields.next()?.parse().ok()?,
            sent: fields.next()?.parse().ok()?,
            path: fields.next()?,
            token: fields.next()?,
            body: fields.next()?,
        };
        (packet.serial > 0 && fields.next().is_none()).then_some(packet)
    }
}

fn answer(channel: &BroadcastChannel, serial: u32, status: u16, data: Value) -> bool {
    let message = json!([serial, status, data]).to_string();
    channel.post_message(&JsValue::from_str(&message)).is_ok()
}

fn command(word: &str) -> bool {
    matches!(
        word,
        "undo"
            | "redo"
            | "pen"
            | "pencil"
            | "brush"
            | "eraser"
            | "blend"
            | "fill"
            | "previous"
            | "next"
            | "play"
            | "zoom_in"
            | "zoom_out"
            | "fit"
            | "flip"
            | "size_up"
            | "size_down"
    ) || word
        .strip_prefix("color=#")
        .is_some_and(|rgb| rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn admit(log: &mut VecDeque<Instant>, now: Instant, count: usize, period: Duration) -> bool {
    while log
        .front()
        .is_some_and(|t| now.saturating_duration_since(*t) >= period)
    {
        log.pop_front();
    }
    if log.len() >= count {
        return false;
    }
    log.push_back(now);
    true
}

fn token(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn decimal(value: &str, n: usize) -> bool {
    value.len() == n && value.bytes().all(|b| b.is_ascii_digit())
}

fn random() -> io::Result<u128> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| io::ErrorKind::Other)?;
    Ok(u128::from_be_bytes(bytes))
}

fn digits(width: usize, available: impl Fn(&str) -> bool) -> io::Result<String> {
    let range = 10_u32.pow(width as u32);
    let usable = u32::MAX - (u32::MAX % range);
    for _ in 0..16 {
        let n = getrandom::u32().map_err(|_| io::ErrorKind::Other)?;
        if n < usable {
            let value = format!("{:0width$}", n % range);
            if available(&value) {
                return Ok(value);
            }
        }
    }
    Err(io::ErrorKind::Other.into())
}

// Same Response contract as the phone. Only a fresh random identifier is
// substituted into this script. Never interpolate labels, codes or commands.
const ADAPTER: &str = r#"<script>
(() => {
    "use strict";
    window.opener = null;
    const host = "__CHANNEL__";
    let serial = 0, active;
    const denied = () => new Response(null, {status: 403});
    const valid = value => typeof value === "string" && /^[a-f0-9]{32}$/.test(value);

    // Use one listener per outstanding request. Each listener cleans up
    // on a response, revocation or timeout. Nothing is resent.
    function exchange(receive, send, path, token, body) {
        const id = ++serial;
        return new Promise((resolve, reject) => {
            function finish(result) {
                clearTimeout(timer);
                receive.removeEventListener("message", answer);
                if (result) resolve(result);
                else reject(new Error());
            }
            function answer({data}) {
                if (data === "closed") return finish([403, null]);
                if (typeof data !== "string" || data.length > 512) return;
                let reply;
                try { reply = JSON.parse(data); } catch { return; }
                if (!Array.isArray(reply) || reply.length !== 3 || reply[0] !== id) return;
                const [, status, value] = reply;
                if (status === 200 && path === "/pair" &&
                    valid(value?.ticket) && typeof value.check === "string" &&
                    /^[0-9]{4}$/.test(value.check)) return finish([status, value]);
                if (status === 200 && path === "/state" &&
                    ["pending", "connected"].includes(value?.status)) return finish([status, value]);
                if (status === 200 && path === "/send" && value?.status === "connected" &&
                    ["changed", "unchanged", "blocked", "expired"].includes(value.result)) {
                    return finish([status, value]);
                }
                if ((status === 204 && path === "/leave") ||
                    status === 403 || status === 429) finish([status, null]);
            }
            const timer = setTimeout(() => finish(null), 4500);
            receive.addEventListener("message", answer);
            try { send.postMessage([id, Date.now(), path, token, body].join("|")); }
            catch { finish(null); }
        });
    }

    function disconnect(link) {
        if (active === link) active = null;
        link.bus.close();
    }

    globalThis.localSuePair = async (path, token, command = "") => {
        let result;
        if (path === "/pair") {
            if (active) return denied();
            const nonce = crypto.getRandomValues(new Uint8Array(16));
            const peer = Array.from(nonce, byte => byte.toString(16).padStart(2, "0")).join("");
            const inbox = new BroadcastChannel(host + ".reply." + peer);
            const lobby = new BroadcastChannel(host);
            try {
                result = await exchange(inbox, lobby, path, token, peer);
            } finally {
                inbox.close();
                lobby.close();
            }
            if (result[0] === 200) {
                const ticket = result[1].ticket;
                const bus = new BroadcastChannel(host + ".control." + ticket);
                const link = {ticket, bus};
                active = link;
                bus.onmessage = event => {
                    if (event.data === "closed") disconnect(link);
                };
            }
        } else {
            const link = active;
            if (!link || link.ticket !== token) return denied();
            if (path === "/leave") active = null;
            try {
                result = await exchange(link.bus, link.bus, path, token, command);
            } finally {
                if (path === "/leave" || result?.[0] === 403) disconnect(link);
            }
        }
        const [status, data] = result;
        return new Response(data ? JSON.stringify(data) : null, {status});
    };
})();
</script>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_have_one_serial_and_one_closed_control() {
        let r = Request::parse("12|1200|/send|token|color=#FE30A1").unwrap();
        assert_eq!(
            (r.serial, r.sent, r.path, r.token),
            (12, 1200, "/send", "token")
        );
        assert!(command(r.body));
        assert!(Request::parse("1|1200|/send|token|undo|redo").is_none());
        assert!(Request::parse("0|1200|/leave|token|").is_none());
        for word in [
            "",
            "save",
            "play\n",
            "color=#FFE",
            "color=#1234567",
            "color=#00000Z",
        ] {
            assert!(!command(word));
        }
    }

    #[test]
    fn background_delay_counts_against_the_tap_lifetime() {
        assert_eq!(fresh(140, 150, 154), None);
        assert_eq!(fresh(150, 150, 154), None);
        assert!(fresh(151, 150, 154).is_some());
        assert_eq!(lifetime(100, 100), Some(TAP));
        assert_eq!(lifetime(100, 1099), Some(Duration::from_millis(1)));
        assert_eq!(lifetime(100, 1100), None);
        assert_eq!(lifetime(100, 99), None);
        assert_eq!(lifetime(1, u64::MAX), None);
    }

    #[test]
    fn adapter_has_no_network_or_file_api() {
        assert_eq!(ADAPTER.matches("__CHANNEL__").count(), 1);
        for api in [
            "fetch(",
            "XMLHttpRequest",
            "WebSocket",
            "FileReader",
            "localStorage",
        ] {
            assert!(!ADAPTER.contains(api));
        }
    }
}
