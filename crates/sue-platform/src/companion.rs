//! An explicitly started, single-controller remote for a trusted LAN.
//! The transport carries a static page and short control words. The app
//! decides which words have meaning. Plain HTTP offers no confidentiality.

mod feedback;
mod http;
mod server;

#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::time::Instant;
use feedback::Display;
pub use feedback::{Readout, ResultCode, Tap};
use http::{Action, Reply};

const CODE_LIFE: Duration = Duration::from_secs(300);
const APPROVAL_LIFE: Duration = Duration::from_secs(60);
const IDLE_LIFE: Duration = Duration::from_secs(600);
const CONTROL_LIFE: Duration = Duration::from_secs(1);

/// Operational private IPv4 interfaces, without loopback or duplicates.
/// This only reads the local interface list.
#[must_use]
pub fn addresses() -> Vec<Ipv4Addr> {
    let mut addresses: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| match interface.ip() {
            IpAddr::V4(ip) if interface.is_oper_up() && ip.is_private() => Some(ip),
            _ => None,
        })
        .collect();
    addresses.sort_unstable();
    addresses.dedup();
    addresses
}

/// The host only sees the peer address and an approval check. The ticket
/// stays private to the transport and the browser that received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Available for a new pair request.
    Waiting,
    /// Compare the check shown on both devices before allowing control.
    Pending { peer: String, check: String },
    /// Only this controller can submit controls.
    Connected { peer: String },
    /// The listener is closed.
    Stopped,
}

/// Owns one ephemeral listener. Dropping it revokes the controller and
/// closes the listening socket without waiting for network reads or writes.
pub struct Host {
    url: String,
    shared: Shared,
}

impl Host {
    /// Listen on one RFC 1918 or loopback address. The page is fixed for
    /// this host's lifetime. No filesystem or network resource is fetched.
    ///
    /// # Errors
    /// Invalid address, unavailable entropy, bind or worker startup failure.
    pub fn start(ip: Ipv4Addr, page: &str) -> io::Result<Self> {
        if !local(ip) || page.len() > 256 * 1024 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let listener = TcpListener::bind((ip, 0))?;
        listener.set_nonblocking(true)?;
        let authority = listener.local_addr()?.to_string();
        let url = format!("http://{authority}/");
        let shared = Arc::new(Mutex::new(State::new(listener)?));
        server::start(Arc::clone(&shared), authority, page)?;
        Ok(Self { url, shared })
    }

    /// The HTTP base URL, including the trailing slash, without credentials.
    #[must_use]
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// Six decimal digits for pairing, or empty when stopped. Keep the
    /// code in the URL fragment if handing it to a browser.
    #[must_use]
    pub fn code(&self) -> String {
        state(&self.shared).code.clone()
    }

    /// Current state, including timeouts even if the listener is idle.
    #[must_use]
    pub fn status(&self) -> Status {
        let state = state(&self.shared);
        match &state.controller {
            Some(client) if client.approved => Status::Connected {
                peer: client.peer.to_string(),
            },
            Some(client) => Status::Pending {
                peer: client.peer.to_string(),
                check: client.check.clone(),
            },
            None if state.listener.is_some() => Status::Waiting,
            None => Status::Stopped,
        }
    }

    /// Approve the pending request whose check was actually displayed.
    /// A late or repeated click cannot approve a replacement controller.
    pub fn allow(&self, expected_check: &str) {
        let mut state = state(&self.shared);
        if let Some(client) = state.controller.as_mut()
            && !client.approved
            && client.check == expected_check
        {
            client.approved = true;
            state.stop_at = Instant::now() + IDLE_LIFE;
        }
    }

    /// Deny, disconnect or replace the invitation. Discard queued controls.
    pub fn reject(&self) {
        let mut state = state(&self.shared);
        let now = Instant::now();
        state.reset(now);
        state.stop_at = now + IDLE_LIFE;
    }

    /// Take one fresh approved control. Expiry or revocation never
    /// delivers a word, even after a stalled frame.
    #[must_use]
    pub fn pop(&self) -> Option<Tap> {
        let mut state = state(&self.shared);
        let now = Instant::now();
        let client = state.controller.as_mut()?;
        let (expires, tap) = client.queued.take()?;
        if now >= expires {
            client.result = Some(ResultCode::Expired);
            return None;
        }
        state.stop_at = now + IDLE_LIFE;
        Some(tap)
    }

    /// Publish the current readout together with any completed tap.
    /// A passive refresh does not extend the idle deadline.
    pub fn publish(&self, data: Readout, completed: Option<(Tap, ResultCode)>) {
        let mut state = state(&self.shared);
        if let Some(client) = state.controller.as_mut().filter(|c| c.approved) {
            if let Some((tap, result)) = completed {
                // A disconnected pad and its replacement may both use
                // serial 1. Never publish a late reply to the new pad.
                if !Arc::ptr_eq(&client.session, &tap.session) || client.last != tap.serial {
                    return;
                }
                client.result = Some(result);
            }
            client.display.update(Instant::now(), data);
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        state(&self.shared).stop();
    }
}

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback()
}

type Shared = Arc<Mutex<State>>;

// Serialize only the authority check and state transition. Reading and
// writing the browser's socket happens outside this lock.
fn state(shared: &Shared) -> MutexGuard<'_, State> {
    let mut state = shared.lock().unwrap_or_else(|poisoned| {
        let mut state = poisoned.into_inner();
        state.stop();
        state
    });
    let now = Instant::now();
    // The worker checks these too. Remote requests or polling a forgotten
    // browser tab cannot keep a listener alive without local activity.
    if now >= state.stop_at {
        state.stop();
    } else if now >= state.deadline && state.controller.as_ref().is_none_or(|c| !c.approved) {
        state.reset(now);
    }
    state
}

struct Controller {
    peer: Ipv4Addr,
    ticket: String,
    check: String,
    approved: bool,
    display: Display,
    session: Arc<()>,
    last: u32,
    queued: Option<(Instant, Tap)>,
    result: Option<ResultCode>,
}

struct State {
    listener: Option<TcpListener>,
    code: String,
    // A delayed approval must never match a later invitation, even after
    // multiple replacements. At most 10,000 values per listener.
    checks: BTreeSet<String>,
    controller: Option<Controller>,
    deadline: Instant,
    stop_at: Instant,
    guesses: Limit,
    sends: Limit,
}

impl State {
    fn new(listener: TcpListener) -> io::Result<Self> {
        Ok(Self {
            listener: Some(listener),
            code: digits(6, |_| true)?,
            checks: BTreeSet::new(),
            controller: None,
            deadline: Instant::now() + CODE_LIFE,
            stop_at: Instant::now() + IDLE_LIFE,
            guesses: Limit::default(),
            sends: Limit::default(),
        })
    }

    fn stop(&mut self) {
        self.listener = None;
        self.code.clear();
        self.controller = None;
    }

    fn reset(&mut self, now: Instant) {
        if self.listener.is_none() {
            return;
        }
        let Ok(code) = digits(6, |value| value != self.code) else {
            self.stop();
            return;
        };
        self.code = code;
        self.controller = None;
        self.sends = Limit::default();
        self.deadline = now + CODE_LIFE;
    }

    fn pair(&mut self, peer: Ipv4Addr, code: &str, now: Instant) -> Reply {
        if self.listener.is_none() || self.controller.is_some() {
            return Reply::Forbidden;
        }
        // Global to this host, so changing address or rotating the invitation
        // cannot bypass the attempt limit.
        if !self.guesses.admit(now, 6, Duration::from_secs(30)) {
            return Reply::Limited;
        }
        if self.code != code {
            return Reply::Forbidden;
        }
        let (Ok(ticket), Ok(check)) = (ticket(), digits(4, |value| !self.checks.contains(value)))
        else {
            self.stop();
            return Reply::Forbidden;
        };
        self.checks.insert(check.clone());
        let reply =
            Reply::Json(serde_json::json!({ "ticket": ticket, "check": check }).to_string());
        self.controller = Some(Controller {
            peer,
            ticket,
            check,
            approved: false,
            display: Display::default(),
            session: Arc::new(()),
            last: 0,
            queued: None,
            result: None,
        });
        self.deadline = now + APPROVAL_LIFE;
        reply
    }

    // None means this socket must wait for the studio to finish one tap.
    // All other sockets (including Disconnect) remain serviceable.
    fn control(
        &mut self,
        peer: Ipv4Addr,
        ticket: &str,
        action: Action<'_>,
        now: Instant,
    ) -> Option<Reply> {
        let Some(client) = self.controller.as_mut() else {
            return Some(Reply::Forbidden);
        };
        if client.peer != peer || ticket != client.ticket {
            return Some(Reply::Forbidden);
        }
        Some(match action {
            Action::State => Reply::Json(
                client
                    .display
                    .response(now, client.approved, None)
                    .to_string(),
            ),
            Action::Leave => {
                self.reset(now);
                Reply::Empty
            }
            Action::Send(_, _) if !client.approved => Reply::Forbidden,
            Action::Send(serial, word) => {
                if serial <= client.last
                    || (client.last != 0 && client.result.is_none())
                    || !self.sends.admit(now, 24, Duration::from_secs(1))
                {
                    return Some(Reply::Limited);
                }
                client.last = serial;
                client.result = None;
                client.queued = Some((
                    now + CONTROL_LIFE,
                    Tap {
                        serial,
                        word: word.to_owned(),
                        session: Arc::clone(&client.session),
                    },
                ));
                return None;
            }
        })
    }

    fn receipt(&mut self, ticket: &str, serial: u32, now: Instant) -> Option<Reply> {
        let Some(client) = self.controller.as_mut() else {
            return Some(Reply::Forbidden);
        };
        if !client.approved || client.ticket != ticket || client.last != serial {
            return Some(Reply::Forbidden);
        }
        if client
            .queued
            .as_ref()
            .is_some_and(|(expires, _)| now >= *expires)
        {
            client.queued = None;
            client.result = Some(ResultCode::Expired);
        }
        let result = client.result?;
        Some(Reply::Json(
            client.display.response(now, true, Some(result)).to_string(),
        ))
    }
}

#[derive(Default)]
struct Limit(VecDeque<Instant>);

impl Limit {
    fn admit(&mut self, now: Instant, count: usize, period: Duration) -> bool {
        while self
            .0
            .front()
            .is_some_and(|&time| now.saturating_duration_since(time) >= period)
        {
            self.0.pop_front();
        }
        if self.0.len() >= count {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

fn ticket() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| io::ErrorKind::Other)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

// Rejection sampling keeps the available codes equally likely. Fail closed
// on repeated collisions, including exhaustion of the approval checks.
fn digits(width: usize, available: impl Fn(&str) -> bool) -> io::Result<String> {
    let range = 10_u32.pow(width as u32);
    let usable = u32::MAX - (u32::MAX % range);
    for _ in 0..16 {
        let n = getrandom::u32().map_err(|_| io::ErrorKind::Other)?;
        if n < usable {
            let text = format!("{:0width$}", n % range);
            if available(&text) {
                return Ok(text);
            }
        }
    }
    Err(io::ErrorKind::Other.into())
}
