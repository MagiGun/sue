//! A read-only local origin with two exact GET routes and no directory.
//! One resource per socket. Unrecognized origins and malformed requests
//! are rejected before the player or pose is sent.
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::Duration,
};
use sue_core::clock::Instant;

const LIMIT: usize = 8 * 1024;
const POLICY: &str = "Connection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: frame-ancestors 'none'\r\n";
const REJECT: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const BLOCK: usize = 256 * 1024;

pub(super) struct Site {
    authority: String,
    origin: String,
    path: String,
    motion: Option<String>,
    page: Vec<u8>,
    head: Vec<u8>,
    events: Vec<u8>,
}

impl Site {
    pub(super) fn new(authority: String, path: String, page: Vec<u8>, vmc: bool) -> Self {
        let head=format!("HTTP/1.1 200 OK\r\n{POLICY}Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n",page.len()).into_bytes();
        let events = format!(
            "HTTP/1.1 200 OK\r\n{POLICY}Content-Type: text/event-stream\r\n\r\nretry: 1500\n\n"
        )
        .into_bytes();
        let origin = format!("http://{authority}");
        let motion = vmc.then(|| format!("{path}motion"));
        Self {
            authority,
            origin,
            path,
            motion,
            page,
            head,
            events,
        }
    }

    fn authorize(&self, request: &[u8]) -> Option<Phase> {
        let header = std::str::from_utf8(request)
            .ok()?
            .strip_suffix("\r\n\r\n")?;
        let mut lines = header.split("\r\n");
        let line = lines.next()?;
        let path = line.strip_prefix("GET ")?.strip_suffix(" HTTP/1.1")?;
        let mut host = false;
        let mut origin = false;
        let mut site = false;
        let mut sse = false;
        for header in lines {
            let (key, value) = header.split_once(':')?;
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                || value.contains(['\r', '\n', '\0'])
            {
                return None;
            }
            let value = value.trim();
            match key.to_ascii_lowercase().as_str() {
                "host" if !host && value == self.authority => host = true,
                "origin" if !origin && value == self.origin => origin = true,
                "sec-fetch-site" if !site && matches!(value, "none" | "same-origin") => site = true,
                "accept" if value == "text/event-stream" => sse = true,
                "origin" | "host" | "sec-fetch-site" | "transfer-encoding" | "content-length"
                | "upgrade" => return None,
                _ => (),
            }
        }
        if !host {
            return None;
        }
        if path == self.path {
            Some(Phase::PageHead)
        } else if sse && self.motion.as_deref() == Some(path) {
            Some(Phase::EventHead)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Read,
    PageHead,
    Page,
    EventHead,
    Event,
    Reject,
}

pub(super) struct Client {
    socket: TcpStream,
    phase: Phase,
    offset: usize,
    deadline: Instant,
    scratch: Vec<u8>,
    version: u64,
}

impl Client {
    pub(super) fn new(socket: TcpStream, now: Instant) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        socket.set_nodelay(true)?;
        Ok(Self {
            socket,
            phase: Phase::Read,
            offset: 0,
            deadline: now + Duration::from_secs(3),
            scratch: Vec::new(),
            version: 0,
        })
    }
    pub(super) fn sending(&self) -> bool {
        matches!(self.phase, Phase::Page | Phase::PageHead)
    }

    pub(super) fn poll(&mut self, now: Instant, site: &Site, version: u64, event: &str) -> bool {
        if now >= self.deadline {
            return false;
        }
        if self.phase == Phase::Read {
            let mut buf = [0u8; 2048];
            match self.socket.read(&mut buf) {
                Ok(0) => return false,
                Ok(n) => self.scratch.extend_from_slice(&buf[..n]),
                Err(e) => return again(&e),
            }
            if self.scratch.len() > LIMIT {
                return false;
            }
            if !self.scratch.ends_with(b"\r\n\r\n") {
                return true;
            }
            self.phase = site.authorize(&self.scratch).unwrap_or(Phase::Reject);
            self.scratch.clear();
        }
        let bytes = match self.phase {
            Phase::Read => return true,
            Phase::Reject => REJECT,
            Phase::PageHead => &site.head[..],
            Phase::Page => &site.page[..],
            Phase::EventHead => &site.events[..],
            Phase::Event => {
                if self.offset == 0 {
                    if self.version == version {
                        return true;
                    }
                    self.scratch.clear();
                    self.scratch.extend_from_slice(event.as_bytes());
                    self.version = version;
                }
                &self.scratch[..]
            }
        };
        let end = (self.offset + BLOCK).min(bytes.len());
        match self.socket.write(&bytes[self.offset..end]) {
            Ok(0) => return false,
            Ok(n) => self.offset += n,
            Err(e) => return again(&e),
        }
        self.deadline = now + Duration::from_secs(5);
        if self.offset == bytes.len() {
            self.offset = 0;
            self.phase = match self.phase {
                Phase::PageHead => Phase::Page,
                Phase::EventHead | Phase::Event => Phase::Event,
                _ => return false,
            };
        }
        true
    }
}

fn again(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}
