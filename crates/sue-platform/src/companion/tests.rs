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
    let field = if path == "pair" { "Code" } else { "Ticket" };
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n\
         X-Sue-{field}: {credential}\r\nContent-Type: text/plain;charset=UTF-8\r\n\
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
    for word in ["brush_size=12", "color=#ffa048", "undo"] {
        assert_eq!(post(&host, "send", &ticket, word).0, 204);
    }
    assert_eq!(host.pop().as_deref(), Some("brush_size=12"));
    assert_eq!(host.pop().as_deref(), Some("color=#ffa048"));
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
            state.control(other, &ticket, Action::Send("undo"), now),
            Reply::Forbidden
        ));
        assert!(matches!(
            state.control(LOCAL, &ticket, Action::State, now),
            Reply::Json(_)
        ));
        assert_eq!(state.stop_at, deadline);
        for index in 0..QUEUE_LIMIT {
            let at = now + Duration::from_secs((index / 24) as u64);
            assert!(matches!(
                state.control(LOCAL, &ticket, Action::Send("undo"), at),
                Reply::Empty
            ));
            if index == 23 {
                assert!(matches!(
                    state.control(LOCAL, &ticket, Action::Send("undo"), at),
                    Reply::Limited
                ));
            }
        }
        assert!(matches!(
            state.control(
                LOCAL,
                &ticket,
                Action::Send("undo"),
                now + Duration::from_secs(4)
            ),
            Reply::Limited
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
        for (at, word) in [(now - CONTROL_LIFE, "undo"), (now, "redo")] {
            assert!(matches!(
                state.control(LOCAL, &ticket, Action::Send(word), at),
                Reply::Empty
            ));
        }
    }
    assert_eq!(host.pop().as_deref(), Some("redo"));
    assert!(host.pop().is_none());
    assert_eq!(post(&host, "send", &ticket, "undo").0, 204);
    host.reject();
    assert!(host.pop().is_none());
    assert_eq!(post(&host, "state", &ticket, "").0, 403);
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
    assert_eq!(post(&host, "send", &ticket, "redo").0, 204);
    let shared = Arc::clone(&host.shared);
    drop(host);
    let state = state(&shared);
    assert!(state.listener.is_none() && state.controller.is_none());
    assert!(state.code.is_empty() && state.controls.is_empty());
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
            "POST /send HTTP/1.1\r\nHost: 127.0.0.1:12345\r\nOrigin: http://127.0.0.1:12345\r\nX-Sue-Ticket: {}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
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
        Ok(Some(Request::Control(_, Action::Send(_))))
    ));
    assert!(
        site.parse(valid.replace("text/plain", "text/html").as_bytes())
            .is_err()
    );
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
