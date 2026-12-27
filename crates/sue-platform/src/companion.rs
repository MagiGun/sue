//! An explicitly started, single-controller remote for a trusted LAN.
//! The transport carries a static page and short control words. The app
//! decides which words have meaning. Plain HTTP offers no confidentiality.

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
use http::{Action, Reply};

const CODE_LIFE: Duration = Duration::from_secs(300);
const APPROVAL_LIFE: Duration = Duration::from_secs(60);
const IDLE_LIFE: Duration = Duration::from_secs(600);
const CONTROL_LIFE: Duration = Duration::from_secs(1);
const QUEUE_LIMIT: usize = 64;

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

    /// Take one fresh approved control. Discard delayed taps after a stall
    /// or time in the background. The app must still match a known action.
    pub fn pop(&self) -> Option<String> {
        let mut state = state(&self.shared);
        let now = Instant::now();
        while let Some((received, word)) = state.controls.pop_front() {
            if now.saturating_duration_since(received) < CONTROL_LIFE {
                state.stop_at = now + IDLE_LIFE;
                return Some(word);
            }
        }
        None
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
    controls: VecDeque<(Instant, String)>,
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
            controls: VecDeque::new(),
        })
    }

    fn stop(&mut self) {
        self.listener = None;
        self.code.clear();
        self.controller = None;
        self.controls.clear();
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
        self.controls.clear();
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
        });
        self.deadline = now + APPROVAL_LIFE;
        reply
    }

    fn control(&mut self, peer: Ipv4Addr, ticket: &str, action: Action<'_>, now: Instant) -> Reply {
        let Some(client) = self.controller.as_ref() else {
            return Reply::Forbidden;
        };
        if client.peer != peer || ticket != client.ticket {
            return Reply::Forbidden;
        }
        match action {
            Action::State => {
                let status = if client.approved {
                    "connected"
                } else {
                    "pending"
                };
                Reply::Json(serde_json::json!({ "status": status }).to_string())
            }
            Action::Leave => {
                self.reset(now);
                Reply::Empty
            }
            Action::Send(_) if !client.approved => Reply::Forbidden,
            Action::Send(word) => {
                if self.controls.len() >= QUEUE_LIMIT
                    || !self.sends.admit(now, 24, Duration::from_secs(1))
                {
                    return Reply::Limited;
                }
                self.controls.push_back((now, word.to_owned()));
                Reply::Empty
            }
        }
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
