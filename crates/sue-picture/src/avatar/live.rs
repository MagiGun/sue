//! Opt-in streaming of a single generated avatar on this device. No filesystem
//! routes, remote interfaces, cookies, persistent addresses or tracking logs.
//! Paint and the CLI both own a handle. Dropping it stops the listener.
mod http;
#[cfg(test)]
mod tests;
mod vmc;

use super::{Rig, Studio, stream};
use std::{
    fmt, io,
    net::{Ipv4Addr, TcpListener, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use sue_core::clock::Instant;
use vmc::Source;

/// A local browser source. A new address is made for each run.
/// Only the generated player and the optional face pose can leave the host.
pub struct Live {
    url: String,
    vmc: Option<u16>,
    state: Arc<Status>,
    worker: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Status {
    done: AtomicBool,
    tracking: AtomicBool,
}

impl fmt::Debug for Live {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Live")
            .field("vmc", &self.vmc)
            .finish_non_exhaustive()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.state.done.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            // All sockets are non-blocking. Release the port before returning so
            // the artist can immediately start a second take on the same port.
            let _ = worker.join();
        }
    }
}

impl Live {
    /// Prepare the same player as an HTML export. A VMC port enables
    /// optional tracking from a local sender. Use zero for a free port.
    /// Run on a worker. No listener exists until encoding has succeeded.
    ///
    /// # Errors
    /// Reports unsupported hosts, export failures and unavailable ports.
    pub fn start(studio: &mut Studio, rig: &Rig, vmc: Option<u16>) -> Result<Self, String> {
        let page = stream::hosted(
            studio.encoded()?,
            &rig.expressions,
            &rig.take,
            vmc.is_some(),
        )?;
        Self::bind(page, vmc)
    }

    /// Paste this address into an OBS browser source or Warudo browser screen.
    /// It is valid only while the owning host is running.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The bound UDP port, if the artist opted into VMC input.
    #[must_use]
    pub fn vmc_port(&self) -> Option<u16> {
        self.vmc
    }

    /// True if this link's receiver recently received a valid head or face.
    #[must_use]
    pub fn tracking(&self) -> bool {
        self.state.tracking.load(Ordering::Relaxed)
    }

    /// Whether the network worker is still attached.
    #[must_use]
    pub fn running(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    fn bind(page: Vec<u8>, vmc: Option<u16>) -> Result<Self, String> {
        let failed = || tr!("avatar-live-failed");
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|_| failed())?;
        let path = format!("/sue/{:032x}/", u128::from_be_bytes(bytes));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| failed())?;
        listener.set_nonblocking(true).map_err(|_| failed())?;
        let authority = listener.local_addr().map_err(|_| failed())?.to_string();
        let url = format!("http://{authority}{path}");
        let receiver = vmc
            .map(|port| {
                let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, port))
                    .map_err(|_| tr!("avatar-live-port-used", port = port.to_string()))?;
                socket.set_nonblocking(true).map_err(|_| failed())?;
                Ok::<_, String>(socket)
            })
            .transpose()?;
        let vmc = receiver
            .as_ref()
            .map(|s| s.local_addr())
            .transpose()
            .map_err(|_| failed())?
            .map(|a| a.port());
        let state = Arc::new(Status::default());
        let stop = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("sue-avatar-live".to_owned())
            .spawn(move || {
                let site = http::Site::new(authority, path, page, receiver.is_some());
                run(listener, receiver, &site, &stop);
            })
            .map_err(|_| failed())?;
        Ok(Self {
            url,
            vmc,
            state,
            worker: Some(worker),
        })
    }
}

// A single worker services bounded requests. No connection can hold up
// another with a slow read or accumulate a backlog of old camera frames.
fn run(listener: TcpListener, receiver: Option<UdpSocket>, site: &http::Site, state: &Status) {
    let mut clients = Vec::new();
    let mut tracker = Source::default();
    let mut packet = vec![0u8; 65_536];
    let mut next_send = Instant::now();
    let mut heartbeat = Instant::now();
    let mut last = None;
    let mut event = String::from("data: null\n\n");
    let mut version = 1u64;
    while !state.done.load(Ordering::Acquire) {
        let now = Instant::now();
        for _ in 0..8 {
            match listener.accept() {
                Ok((socket, peer)) if peer.ip().is_loopback() && clients.len() < 12 => {
                    if let Ok(client) = http::Client::new(socket, now) {
                        clients.push(client);
                    }
                }
                Ok(_) => (),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) =>
                {
                    break;
                }
                Err(_) => return,
            }
        }
        if let Some(socket) = &receiver {
            // VMC can send a separate datagram per bone and expression.
            for _ in 0..512 {
                let Ok((size, peer)) = socket.recv_from(&mut packet) else {
                    break;
                };
                if !peer.ip().is_loopback() {
                    continue;
                }
                tracker.ingest(peer, &packet[..size], now);
                if state.done.load(Ordering::Relaxed) {
                    return;
                }
            }
            let pose = tracker.sample(now);
            state.tracking.store(pose.is_some(), Ordering::Relaxed);
            if (pose != last && (now >= next_send || pose.is_none())) || now >= heartbeat {
                next_send = now + Duration::from_millis(15);
                last = pose;
                version = version.wrapping_add(1);
                heartbeat = now + Duration::from_millis(if pose.is_some() { 200 } else { 800 });
                let values = serde_json::to_string(&pose).unwrap_or_else(|_| "null".to_owned());
                event = format!("data: {values}\n\n");
            }
        }
        clients.retain_mut(|c| c.poll(now, site, version, &event));
        // Flush a large page without throttling it to one TCP write per frame.
        let sending = clients.iter().any(http::Client::sending);
        thread::park_timeout(Duration::from_millis(if sending {
            2
        } else if receiver.is_some() {
            8
        } else {
            32
        }));
    }
}
