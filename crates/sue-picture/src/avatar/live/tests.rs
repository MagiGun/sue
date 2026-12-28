use super::*;
use std::{
    io::{Read, Write},
    net::TcpStream,
};

fn request(host: &Live, path: &str, other: &str) -> Vec<u8> {
    let (authority, _) = route(host);
    let mut wire = TcpStream::connect(authority).unwrap();
    wire.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        wire,
        "GET {path} HTTP/1.1\r\nHost: {authority}\r\n{other}\r\n"
    )
    .unwrap();
    let mut reply = Vec::new();
    wire.read_to_end(&mut reply).unwrap();
    reply
}
fn route(host: &Live) -> (&str, &str) {
    let addr = host.url().strip_prefix("http://").unwrap();
    addr.split_at(addr.find('/').unwrap())
}

#[test]
fn serve_only_generated_bytes_over_one_loopback_path() {
    let host = Live::bind(b"test avatar contents".to_vec(), None).unwrap();
    let (authority, path) = route(&host);
    assert!(authority.starts_with("127.0.0.1:"));
    assert!(!format!("{host:?}").contains(path));
    let origin = format!("Origin: http://{authority}\r\nSec-Fetch-Site: same-origin\r\n");
    for headers in ["", "Sec-Fetch-Site: none\r\n", &origin] {
        let reply = request(&host, path, headers);
        let page = std::str::from_utf8(&reply).unwrap();
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("Cache-Control: no-store\r\n"));
        assert!(page.ends_with("\r\n\r\ntest avatar contents"));
    }
    for headers in [
        "Origin: https://outside.invalid\r\n",
        "Sec-Fetch-Site: cross-site\r\n",
        "Host: other.invalid\r\n",
        "Content-Length: 2\r\n",
    ] {
        let reply = request(&host, path, headers);
        assert!(reply.starts_with(b"HTTP/1.1 404 "));
    }
    assert!(request(&host, "/", "").starts_with(b"HTTP/1.1 404 "));
    assert!(
        request(
            &host,
            &format!("{path}motion"),
            "Accept: text/event-stream\r\n"
        )
        .starts_with(b"HTTP/1.1 404 ")
    );
    let previous = authority.to_string();
    drop(host);
    assert!(TcpStream::connect(previous).is_err());
}

#[test]
fn local_stream_releases_ports_and_does_not_serve_the_original_document() {
    let (arena, page, _) = crate::avatar::tests::portrait();
    let rig = Rig::load(&arena, page).unwrap();
    let mut studio = Studio::capture(&arena, page, &rig).unwrap();
    let host = Live::start(&mut studio, &rig, Some(0)).unwrap();
    let (_, path) = route(&host);
    let content = String::from_utf8(request(&host, path, "")).unwrap();
    assert!(content.contains("new EventSource('./motion')"));
    assert!(content.contains("id=\"vmcStatus\""));
    assert!(!content.contains("@@VMC@@"));
    assert!(!content.contains("@@SOURCE@@"));
    let port = host.vmc_port().unwrap();
    assert!(Live::bind(Vec::new(), Some(port)).is_err());
    assert!(!host.tracking());
    drop(host);
    let second = Live::start(&mut studio, &rig, None).unwrap();
    let (_, path) = route(&second);
    let content = String::from_utf8(request(&second, path, "")).unwrap();
    assert!(!content.contains("new EventSource("));
    assert!(!content.contains("id=\"vmcStatus\""));
    assert!(second.vmc_port().is_none());
    assert!(UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
}

#[test]
fn face_signal_follows_atomic_batches_and_expires_without_an_apply() {
    let host = Live::bind(b"test".to_vec(), Some(0)).unwrap();
    let (authority, path) = route(&host);
    let mut wire = TcpStream::connect(authority).unwrap();
    wire.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    write!(
        wire,
        "GET {path}motion HTTP/1.1\r\nHost: {authority}\r\nAccept: text/event-stream\r\n\r\n"
    )
    .unwrap();
    let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let dst = (Ipv4Addr::LOCALHOST, host.vmc_port().unwrap());
    let mut lines = io::BufReader::new(wire);
    let next = |input: &mut io::BufReader<TcpStream>| {
        use std::io::BufRead;
        loop {
            let mut line = String::new();
            assert!(input.read_line(&mut line).unwrap() > 0);
            if let Some(value) = line.strip_prefix("data: ") {
                break serde_json::from_str::<serde_json::Value>(value).unwrap();
            }
        }
    };
    assert!(next(&mut lines).is_null());
    let mut val = b"/VMC/Ext/Blend/Val\0\0,sf\0A\0\0\0".to_vec();
    val.extend_from_slice(&0.75f32.to_be_bytes());
    let apply = b"/VMC/Ext/Blend/Apply\0\0\0\0,\0\0\0";
    sender.send_to(&val, dst).unwrap();
    sender.send_to(apply, dst).unwrap();
    let pose = next(&mut lines);
    assert_eq!(pose[10], 0.75);
    assert!(host.tracking());
    for _ in 0..6 {
        if next(&mut lines).is_null() {
            assert!(!host.tracking());
            return;
        }
    }
    panic!("did not release the stale face");
}
