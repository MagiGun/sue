//! The only socket tests run entirely over IPv4 loopback.

use super::http::Request;
use super::*;
use std::io::{Read, Write};
use std::net::{SocketAddrV4, TcpStream};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn host() -> Host {
    let localized = String::from("<title>Sue</title><button>戻す</button>");
    Host::start(LOCAL, &localized).unwrap()
}

fn address(host: &Host) -> SocketAddrV4 {
    let url = host.url();
    let address: SocketAddrV4 = url
        .strip_prefix("http://")
        .unwrap()
        .strip_suffix('/')
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(*address.ip(), LOCAL);
    assert_ne!(address.port(), 0);
    address
}

fn connect(host: &Host) -> TcpStream {
    let timeout = Duration::from_secs(5);
    let stream = TcpStream::connect_timeout(&address(host).into(), timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    stream.set_write_timeout(Some(timeout)).unwrap();
    stream
}

fn exchange(host: &Host, request: &str) -> String {
    let mut stream = connect(host);
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn post(host: &Host, path: &str, credential: &str, body: &str) -> (u16, String) {
    let addr = address(host);
    let serial = if path == "send" {
        "X-Sue-Serial: 1\r\n"
    } else {
        ""
    };
    let field = if path == "pair" { "Code" } else { "Ticket" };
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n\
         {serial}X-Sue-{field}: {credential}\r\nContent-Type: text/plain;charset=UTF-8\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let response = exchange(host, &request);
    let (headers, content) = response.split_once("\r\n\r\n").unwrap();
    let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
    assert!(!headers.contains("Access-Control-Allow"));
    assert!(headers.contains("Cache-Control: no-store"));
    if status == 204 {
        assert!(content.is_empty());
    }
    (status, content.to_owned())
}

fn pair(host: &Host) -> (String, String) {
    let code = host.code();
    assert!(code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit()));
    let (status, answer) = post(host, "pair", &code, "");
    assert_eq!(status, 200);
    let json: serde_json::Value = serde_json::from_str(&answer).unwrap();
    let check = json["check"].as_str().unwrap().to_owned();
    let ticket = json["ticket"].as_str().unwrap().to_owned();
    assert!(check.len() == 4 && check.bytes().all(|c| c.is_ascii_digit()));
    assert!(ticket.len() == 32 && ticket.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        host.status(),
        Status::Pending {
            peer: LOCAL.to_string(),
            check: check.clone()
        }
    );
    (ticket, check)
}

fn readout() -> Readout {
    Readout {
        tool: 2,
        size: 12.,
        locked: false,
        main: [255, 160, 72],
        sub: [255; 3],
        sub_active: false,
        transparent: false,
        zoom: 1.,
        flipped: false,
        frame: 3,
        frames: 12,
        playing: false,
        undo: false,
        redo: true,
    }
}

fn wait_for_tap(host: &Host) -> Tap {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(tap) = host.pop() {
            return tap;
        }
        assert!(Instant::now() < deadline, "studio never received control");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn private_or_loopback_only() {
    for ip in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.2",
        "172.31.0.1",
        "192.168.1.1",
    ] {
        assert!(local(ip.parse().unwrap()));
    }
    for ip in [
        "0.0.0.0",
        "172.32.0.1",
        "172.15.2.3",
        "100.64.0.1",
        "169.254.1.1",
        "203.0.113.1",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        assert!(!local(ip.parse().unwrap()));
    }
}

#[test]
fn loopback_invitation_approval_control_and_disconnect() {
    let host = host();
    let response = exchange(
        &host,
        &format!("GET / HTTP/1.1\r\nHost: {}\r\n\r\n", address(&host)),
    );
    let (headers, page) = response.split_once("\r\n\r\n").unwrap();
    assert_eq!(page, "<title>Sue</title><button>戻す</button>");
    assert!(headers.contains(&format!("Content-Length: {}", page.len())));
    assert!(headers.contains("default-src 'none'") && headers.contains("connect-src 'self'"));
    assert!(
        headers.contains("frame-ancestors 'none'") && headers.contains("Cache-Control: no-store")
    );
    assert!(!headers.contains("Access-Control-Allow"));
    assert_eq!(host.status(), Status::Waiting);

    let initial = host.code();
    let (old, stale_check) = pair(&host);
    host.publish(readout(), None);
    assert_eq!(
        post(&host, "state", &old, ""),
        (200, r#"{"status":"pending"}"#.to_owned())
    );
    assert_eq!(post(&host, "send", &old, "undo").0, 403);
    assert_eq!(post(&host, "pair", &initial, "").0, 403);
    assert!(host.pop().is_none());
    host.reject();
    assert_ne!(initial, host.code());
    assert_eq!(post(&host, "pair", &initial, "").0, 403);
    let (ticket, check) = pair(&host);
    host.allow(&stale_check);
    assert!(matches!(host.status(), Status::Pending { .. }));
    host.allow(&check);
    assert_eq!(
        host.status(),
        Status::Connected {
            peer: LOCAL.to_string()
        }
    );
    assert_eq!(post(&host, "leave", &old, "").0, 403);
    assert_eq!(
        post(&host, "state", &ticket, ""),
        (200, r#"{"status":"connected"}"#.to_owned())
    );
    std::thread::scope(|scope| {
        let sender = scope.spawn(|| post(&host, "send", &ticket, "color=#ffa048"));
        let tap = wait_for_tap(&host);
        assert_eq!(tap.word, "color=#ffa048");
        assert!(host.pop().is_none());
        // Other requests work while the command is waiting for Sue.
        assert_eq!(post(&host, "state", &ticket, "").0, 200);
        assert!(!sender.is_finished());
        host.publish(readout(), Some((tap, ResultCode::Changed)));
        let (status, body) = sender.join().unwrap();
        assert_eq!(status, 200);
        let reply: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"], "changed");
        assert_eq!(reply["pad"]["main"], serde_json::json!([255, 160, 72]));
        assert_eq!(reply["pad"]["frame"], 3);
        assert!(!body.contains(&ticket));
    });
    // Neither a repeated serial nor a refresh may replay that tap.
    assert_eq!(post(&host, "send", &ticket, "undo").0, 429);
    let (_, body) = post(&host, "state", &ticket, "");
    let live: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(live.get("result").is_none());
    assert_eq!(live["pad"]["size"], 12.);
    assert!(host.pop().is_none());
    let code = host.code();
    assert_eq!(post(&host, "leave", &ticket, "").0, 204);
    assert_eq!(host.status(), Status::Waiting);
    assert!(host.pop().is_none());
    assert_ne!(host.code(), code);
    assert_eq!(post(&host, "state", &ticket, "").0, 403);
}

#[test]
fn rate_limits_queue_bounds_peer_identity_and_expiry() {
    let host = host();
    let code = host.code();
    state(&host.shared).deadline = Instant::now();
    assert_ne!(host.code(), code);
    let (_, expired) = pair(&host);
    state(&host.shared).deadline = Instant::now();
    host.allow(&expired);
    assert_eq!(host.status(), Status::Waiting);
    let (ticket, check) = pair(&host);
    host.allow(&check);
    {
        let mut state = state(&host.shared);
        let now = Instant::now();
        let deadline = state.stop_at;
        let other = Ipv4Addr::new(127, 0, 0, 2);
        assert!(matches!(
            state.control(other, &ticket, Action::Send(1, "undo"), now),
            Some(Reply::Forbidden)
        ));
        assert!(matches!(
            state.control(LOCAL, &ticket, Action::State, now),
            Some(Reply::Json(_))
        ));
        assert_eq!(state.stop_at, deadline);
        assert!(
            state
                .control(LOCAL, &ticket, Action::Send(1, "undo"), now)
                .is_none()
        );
        assert!(state.receipt(&ticket, 1, now).is_none());
        // One in flight, regardless of the number of open sockets.
        assert!(matches!(
            state.control(LOCAL, &ticket, Action::Send(2, "redo"), now),
            Some(Reply::Limited)
        ));
        let later = now + CONTROL_LIFE;
        let Some(Reply::Json(data)) = state.receipt(&ticket, 1, later) else {
            panic!("missing expiry")
        };
        assert!(data.contains("expired"));
        for _ in 0..24 {
            assert!(state.sends.admit(later, 24, Duration::from_secs(1)));
        }
        assert!(matches!(
            state.control(LOCAL, &ticket, Action::Send(3, "undo"), later),
            Some(Reply::Limited)
        ));
        assert_eq!(
            state.stop_at, deadline,
            "remote traffic does not extend host lifetime"
        );
        state.stop_at = now;
    }
    assert!(host.pop().is_none());
    assert_eq!(host.status(), Status::Stopped);
    assert!(host.code().is_empty());
}

#[test]
fn old_taps_and_revoked_controls_are_never_delivered() {
    let host = host();
    let (ticket, check) = pair(&host);
    host.allow(&check);
    {
        let mut state = state(&host.shared);
        let now = Instant::now();
        assert!(
            state
                .control(LOCAL, &ticket, Action::Send(1, "undo"), now - CONTROL_LIFE)
                .is_none()
        );
    }
    assert!(host.pop().is_none());
    {
        let mut state = state(&host.shared);
        let now = Instant::now();
        assert!(
            matches!(state.receipt(&ticket, 1, now), Some(Reply::Json(data)) if data.contains("expired"))
        );
        assert!(
            state
                .control(LOCAL, &ticket, Action::Send(2, "redo"), now)
                .is_none()
        );
    }
    let tap = host.pop().unwrap();
    assert_eq!(tap.word, "redo");
    host.publish(readout(), Some((tap, ResultCode::Blocked)));
    {
        let mut state = state(&host.shared);
        let now = Instant::now();
        assert!(
            matches!(state.receipt(&ticket, 2, now), Some(Reply::Json(data)) if data.contains("blocked"))
        );
        assert!(
            state
                .control(LOCAL, &ticket, Action::Send(3, "undo"), now)
                .is_none()
        );
    }
    host.reject();
    assert!(host.pop().is_none());
    assert_eq!(post(&host, "state", &ticket, "").0, 403);
}

#[test]
fn a_late_result_cannot_cross_an_invitation_change() {
    let host = host();
    let (old, check) = pair(&host);
    host.allow(&check);
    assert!(
        state(&host.shared)
            .control(LOCAL, &old, Action::Send(1, "pen"), Instant::now())
            .is_none()
    );
    let stale = host.pop().unwrap();
    host.reject();
    let (ticket, check) = pair(&host);
    host.allow(&check);
    assert!(
        state(&host.shared)
            .control(LOCAL, &ticket, Action::Send(1, "undo"), Instant::now())
            .is_none()
    );
    host.publish(readout(), Some((stale, ResultCode::Changed)));
    let mut state = state(&host.shared);
    let now = Instant::now();
    assert!(state.receipt(&ticket, 1, now).is_none());
    assert!(matches!(
        state.receipt(&old, 1, now),
        Some(Reply::Forbidden)
    ));
    assert!(
        matches!(state.control(LOCAL, &ticket, Action::State, now), Some(Reply::Json(data)) if !data.contains("pad"))
    );
}

#[test]
fn idle_listener_closes_even_when_the_host_is_not_polled() {
    let host = host();
    state(&host.shared).stop_at = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(5);
    // Inspect only the underlying socket. Host methods also enforce expiry.
    while host.shared.lock().unwrap().listener.is_some() {
        assert!(
            Instant::now() < deadline,
            "worker failed to close the listener"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(host.status(), Status::Stopped);
}

#[test]
fn guessing_is_limited_across_invitation_changes() {
    let host = host();
    let mut state = state(&host.shared);
    let now = Instant::now();
    let wrong = if state.code == "000000" {
        "123456"
    } else {
        "000000"
    };
    for _ in 0..6 {
        assert!(matches!(state.pair(LOCAL, wrong, now), Reply::Forbidden));
    }
    state.reset(now);
    let code = state.code.clone();
    assert!(matches!(state.pair(LOCAL, &code, now), Reply::Limited));
    assert!(matches!(
        state.pair(LOCAL, &code, now + Duration::from_secs(30)),
        Reply::Json(_)
    ));
}

#[test]
fn partial_request_never_blocks_the_controller_or_host_shutdown() {
    let host = host();
    let mut idle = connect(&host);
    idle.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    let (ticket, check) = pair(&host);
    host.allow(&check);
    std::thread::scope(|scope| {
        let sender = scope.spawn(|| post(&host, "send", &ticket, "redo"));
        let tap = wait_for_tap(&host);
        host.publish(readout(), Some((tap, ResultCode::Unchanged)));
        assert!(sender.join().unwrap().1.contains("unchanged"));
    });
    let shared = Arc::clone(&host.shared);
    drop(host);
    let state = state(&shared);
    assert!(state.listener.is_none() && state.controller.is_none());
    assert!(state.code.is_empty());
}

#[test]
fn rejects_cross_origin_ambiguous_framing_and_non_control_payloads() {
    let site = http::Site::new("127.0.0.1:12345".to_owned(), "");
    let pair = "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:12345\r\nOrigin: http://127.0.0.1:12345\r\nX-Sue-Code: 123456\r\n\r\n";
    assert!(matches!(
        site.parse(pair.as_bytes()),
        Ok(Some(Request::Pair("123456")))
    ));
    for request in [
        pair.replace("Host:", "Other:"),
        pair.replace("Host: 127.0.0.1", "Host: localhost"),
        pair.replace("Origin:", "Other:"),
        pair.replace("Origin: http:", "Origin: https:"),
        pair.replace("POST", "GET"),
        pair.replace("POST", "OPTIONS"),
        pair.replace("/pair", "/pair?code=123456"),
        pair.replace("Origin:", "Host: 127.0.0.1:12345\r\nOrigin:"),
        pair.replace("Origin:", "Origin: null\r\nOrigin:"),
        pair.replace("Origin:", "Sec-Fetch-Site: cross-site\r\nOrigin:"),
        pair.replace("Origin:", "Access-Control-Request-Method: POST\r\nOrigin:"),
        pair.replace("Origin:", "Transfer-Encoding: chunked\r\nOrigin:"),
        pair.replace(
            "Origin:",
            "Content-Length: 0\r\nContent-Length: 0\r\nOrigin:",
        ),
        pair.replace("Origin:", "X-Sue-Code: 123456\r\nOrigin:"),
        format!("{pair}trailing"),
    ] {
        assert!(site.parse(request.as_bytes()).is_err());
    }
    assert!(matches!(
        site.parse(&vec![b'x'; http::MAX_REQUEST + 1]),
        Err(Reply::Large)
    ));
    let send = |body: &str| {
        format!(
            "POST /send HTTP/1.1\r\nHost: 127.0.0.1:12345\r\nOrigin: http://127.0.0.1:12345\r\nX-Sue-Ticket: {}\r\nX-Sue-Serial: 1\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
            "a".repeat(32),
            body.len()
        )
    };
    let valid = send(&"x".repeat(48));
    for n in 0..valid.len() {
        assert!(matches!(site.parse(&valid.as_bytes()[..n]), Ok(None)));
    }
    assert!(matches!(
        site.parse(valid.as_bytes()),
        Ok(Some(Request::Control(_, Action::Send(1, _))))
    ));
    assert!(
        site.parse(valid.replace("text/plain", "text/html").as_bytes())
            .is_err()
    );
    for bad in [
        "",
        "X-Sue-Serial: 0\r\n",
        "X-Sue-Serial: +1\r\n",
        "X-Sue-Serial: 4294967296\r\n",
        "X-Sue-Serial: 1\r\nX-Sue-Serial: 2\r\n",
    ] {
        let request = valid.replace("X-Sue-Serial: 1\r\n", bad);
        assert!(site.parse(request.as_bytes()).is_err());
    }
    for body in [
        "",
        "undo\n",
        "../file",
        "app.quit",
        "🖼",
        "undo;redo",
        &"a".repeat(49),
    ] {
        assert!(site.parse(send(body).as_bytes()).is_err());
    }
}
