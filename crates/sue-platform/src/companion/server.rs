//! A single nonblocking worker handles a fixed number of short requests.
//! Idle browser preconnects cannot stall another controller request.

use super::http::{Action, MAX_REQUEST, Request, Site};
use super::{Instant, Limit, Shared, state};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const SLOTS: usize = 12;
const TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn start(shared: Shared, authority: String, page: &str) -> io::Result<()> {
    let server = Server {
        shared,
        site: Site::new(authority, page),
    };
    thread::Builder::new()
        .name("sue-companion".to_owned())
        .spawn(move || server.run())
        .map(|_| ())
}

struct Server {
    shared: Shared,
    site: Site,
}

impl Drop for Server {
    fn drop(&mut self) {
        state(&self.shared).stop();
    }
}

impl Server {
    fn run(&self) {
        let mut connections = Vec::with_capacity(SLOTS);
        let mut arrivals = Limit::default();
        loop {
            let now = Instant::now();
            {
                let state = state(&self.shared);
                let Some(listener) = &state.listener else {
                    return;
                };
                // A flood of invalid addresses must also yield to existing readers.
                for _ in 0..(SLOTS - connections.len()).min(4) {
                    let (stream, peer) = match listener.accept() {
                        Ok(incoming) => incoming,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Err(error)
                            if matches!(
                                error.kind(),
                                io::ErrorKind::Interrupted
                                    | io::ErrorKind::ConnectionAborted
                                    | io::ErrorKind::ConnectionReset
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => return,
                    };
                    let SocketAddr::V4(peer) = peer else { continue };
                    if !super::local(*peer.ip()) {
                        continue;
                    }
                    if !arrivals.admit(now, 64, Duration::from_secs(1)) {
                        break;
                    }
                    if stream.set_nonblocking(true).is_ok() {
                        connections.push(Connection::new(stream, *peer.ip(), now));
                    }
                }
            }
            connections.retain_mut(|c| match c.step(self, now) {
                Ok(keep) => keep,
                Err(error) => matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ),
            });
            thread::sleep(Duration::from_millis(if connections.is_empty() {
                20
            } else {
                5
            }));
        }
    }

    fn handle(&self, connection: &mut Connection) -> Option<Arc<[u8]>> {
        if let Some((ticket, serial)) = &connection.waiting {
            let result = state(&self.shared).receipt(ticket, *serial, Instant::now())?;
            return Some(result.wire());
        }
        let peer = connection.peer;
        let request = match self.site.parse(&connection.input[..connection.offset]) {
            Ok(request) => request?,
            Err(error) => return Some(error.wire()),
        };
        let reply = {
            let mut state = state(&self.shared);
            state.listener.as_ref()?;
            let now = Instant::now();
            match request {
                Request::Page => return Some(Arc::clone(&self.site.page)),
                Request::Pair(code) => state.pair(peer, code, now),
                Request::Control(ticket, action) => {
                    let reply = state.control(peer, ticket, action, now);
                    if reply.is_none()
                        && let Action::Send(serial, _) = action
                    {
                        connection.waiting = Some((ticket.to_owned(), serial));
                    }
                    reply?
                }
            }
        };
        Some(reply.wire())
    }
}

struct Connection {
    stream: TcpStream,
    peer: Ipv4Addr,
    deadline: Instant,
    input: Box<[u8]>,
    output: Option<Arc<[u8]>>,
    waiting: Option<(String, u32)>,
    offset: usize,
}

impl Connection {
    fn new(stream: TcpStream, peer: Ipv4Addr, now: Instant) -> Self {
        Self {
            stream,
            peer,
            deadline: now + TIMEOUT,
            input: vec![0; MAX_REQUEST].into_boxed_slice(),
            output: None,
            waiting: None,
            offset: 0,
        }
    }

    // One read and one write per pass at most. Never extend the original
    // deadline for a client trickling bytes or refusing to read.
    fn step(&mut self, server: &Server, now: Instant) -> io::Result<bool> {
        if now >= self.deadline {
            return Ok(false);
        }
        if self.output.is_none() && self.waiting.is_none() {
            let n = self.stream.read(&mut self.input[self.offset..])?;
            if n == 0 {
                return Ok(false);
            }
            self.offset += n;
        }
        if self.output.is_none() {
            let Some(bytes) = server.handle(self) else {
                return Ok(true);
            };
            self.output = Some(bytes);
            self.offset = 0;
        }
        let Some(bytes) = self.output.as_deref() else {
            return Ok(false);
        };
        let n = self.stream.write(&bytes[self.offset..])?;
        self.offset += n;
        Ok(n > 0 && self.offset < bytes.len())
    }
}
