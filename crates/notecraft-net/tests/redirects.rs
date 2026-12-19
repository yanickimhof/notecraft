//! A redirect is a new request to a new address: the guard must see it. These tests run a tiny server on this
//! Mac that answers with redirects and check what the client does with them.
#![allow(clippy::unwrap_used)]

use notecraft_net::{Client, FetchError, Purpose};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

/// A server on a free local port. `answer(path)` gives the status line and extra headers of each reply.
fn serve(answer: fn(&str) -> (u16, String)) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (code, location) = answer(&path);
            let head = if location.is_empty() { String::new() } else { format!("Location: {location}\r\n") };
            let body = "ok";
            let _ = write!(
                s,
                "HTTP/1.1 {code} X\r\n{head}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn local() -> Client {
    Client::new(Purpose::LocalAi, |b| b.http_status_as_error(false))
}

#[test]
fn a_plain_get_hands_back_the_redirect_instead_of_following_it() {
    let base = serve(|_| (302, "http://example.com/".into()));
    // even a client configured to follow redirects does not: the guard would never see the hop
    let c = Client::new(Purpose::LocalAi, |b| b.max_redirects(10).http_status_as_error(false));
    let resp = c.get(&format!("{base}/a")).unwrap().call().unwrap();
    assert_eq!(resp.status().as_u16(), 302);
}

#[test]
fn a_redirect_to_an_address_the_guard_refuses_is_stopped_before_any_connection() {
    // the local model only talks to this Mac: a hop to another host must not leave
    let base = serve(|_| (302, "http://10.255.255.1:9/secret".into()));
    match local().get_following(&format!("{base}/a"), &[]) {
        Err(FetchError::Blocked(b)) => assert_eq!(b.host, "10.255.255.1"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_chain_that_stays_allowed_is_followed_to_the_end() {
    let base = serve(|p| match p {
        "/a" => (302, "/b".into()),
        "/b" => (301, "/c".into()),
        _ => (200, String::new()),
    });
    let resp = local().get_following(&format!("{base}/a"), &[]).unwrap();
    assert_eq!(resp.status().as_u16(), 200);
}

#[test]
fn odd_redirects_are_errors() {
    let base = serve(|_| (302, "file:///etc/passwd".into()));
    assert!(matches!(local().get_following(&format!("{base}/a"), &[]), Err(FetchError::Redirect(_))));
    let base = serve(|_| (302, String::new()));
    assert!(matches!(local().get_following(&format!("{base}/a"), &[]), Err(FetchError::Redirect(_))));
    // a loop ends after a few hops
    let base = serve(|_| (302, "/again".into()));
    assert!(matches!(local().get_following(&format!("{base}/a"), &[]), Err(FetchError::Redirect(_))));
}
