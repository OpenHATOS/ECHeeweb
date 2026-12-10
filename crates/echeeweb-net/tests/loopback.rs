//! Tests of the client against a plain HTTP server on the loopback address.
//! The TLS path is covered by the M0.5 spike (wiki page
//! Research-Spike-M0-5-TLS-With-Rustls-Rustcrypto), because a test with a
//! self-signed certificate would need the certificate check turned off.

use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use echeeweb_net::{Client, Limits, NetError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

/// A route answer. `None` makes the server wait and never answer.
type Route = Option<Vec<u8>>;

struct Server {
    addr: SocketAddr,
    /// The request heads that the server received, lower-cased.
    seen: Arc<Mutex<Vec<String>>>,
}

fn response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\n").into_bytes();
    for (name, value) in headers {
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(body);
    out
}

async fn serve(routes: HashMap<&'static str, Route>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let routes = Arc::new(routes);
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let routes = routes.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if sock.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
                let target = text.split_whitespace().nth(1).unwrap_or("").to_owned();
                log.lock().unwrap().push(text);
                match routes.get(target.as_str()) {
                    Some(Some(bytes)) => {
                        let _ = sock.write_all(bytes).await;
                    }
                    Some(None) => tokio::time::sleep(Duration::from_secs(5)).await,
                    None => {
                        let _ = sock.write_all(&response("404 Not Found", &[], b"")).await;
                    }
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    Server { addr, seen }
}

fn url(server: &Server, path: &str) -> Url {
    Url::parse(&format!("http://{}{path}", server.addr)).expect("url")
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(data).expect("gzip");
    enc.finish().expect("gzip")
}

fn brotli(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
        enc.write_all(data).expect("brotli");
    }
    out
}

#[tokio::test]
async fn gzip_body_is_decoded() {
    let server = serve(HashMap::from([(
        "/gz",
        Some(response(
            "200 OK",
            &[("Content-Encoding", "gzip")],
            &gzip(b"hello world"),
        )),
    )]))
    .await;
    let client = Client::new().unwrap();
    let r = client.get(url(&server, "/gz")).await.unwrap();
    assert_eq!(r.body.as_ref(), b"hello world");
    assert_eq!(r.redirects, 0);
}

#[tokio::test]
async fn brotli_body_is_decoded() {
    let server = serve(HashMap::from([(
        "/br",
        Some(response(
            "200 OK",
            &[("Content-Encoding", "br")],
            &brotli(b"brotli text"),
        )),
    )]))
    .await;
    let client = Client::new().unwrap();
    let r = client.get(url(&server, "/br")).await.unwrap();
    assert_eq!(r.body.as_ref(), b"brotli text");
}

#[tokio::test]
async fn redirects_are_followed_and_counted() {
    let server = serve(HashMap::from([
        (
            "/r1",
            Some(response("302 Found", &[("Location", "/r2")], b"")),
        ),
        (
            "/r2",
            Some(response(
                "301 Moved Permanently",
                &[("Location", "/final")],
                b"",
            )),
        ),
        ("/final", Some(response("200 OK", &[], b"done"))),
    ]))
    .await;
    let client = Client::new().unwrap();
    let r = client.get(url(&server, "/r1")).await.unwrap();
    assert_eq!(r.body.as_ref(), b"done");
    assert_eq!(r.redirects, 2);
    assert_eq!(r.url.path(), "/final");
}

#[tokio::test]
async fn redirect_loop_stops_at_the_limit() {
    let server = serve(HashMap::from([(
        "/loop",
        Some(response("302 Found", &[("Location", "/loop")], b"")),
    )]))
    .await;
    let client = Client::with_limits(Limits {
        max_redirects: 3,
        ..Limits::default()
    })
    .unwrap();
    let err = client.get(url(&server, "/loop")).await.unwrap_err();
    assert!(matches!(err, NetError::TooManyRedirects), "got {err}");
}

#[tokio::test]
async fn cookie_from_a_response_is_sent_back() {
    let server = serve(HashMap::from([
        (
            "/set",
            Some(response(
                "302 Found",
                &[("Location", "/check"), ("Set-Cookie", "sid=abc; Path=/")],
                b"",
            )),
        ),
        ("/check", Some(response("200 OK", &[], b"ok"))),
    ]))
    .await;
    let client = Client::new().unwrap();
    client.get(url(&server, "/set")).await.unwrap();
    let seen = server.seen.lock().unwrap();
    let check = seen
        .iter()
        .find(|h| h.starts_with("get /check "))
        .expect("check request");
    assert!(check.contains("cookie: sid=abc"), "head was {check}");
}

#[tokio::test]
async fn fragment_is_not_sent() {
    let server = serve(HashMap::from([(
        "/frag",
        Some(response("200 OK", &[], b"x")),
    )]))
    .await;
    let client = Client::new().unwrap();
    client.get(url(&server, "/frag#secret")).await.unwrap();
    let seen = server.seen.lock().unwrap();
    assert!(seen[0].starts_with("get /frag "), "head was {}", seen[0]);
    assert!(!seen[0].contains("secret"));
}

#[tokio::test]
async fn body_over_the_limit_is_rejected() {
    let server = serve(HashMap::from([(
        "/big",
        Some(response("200 OK", &[], &[b'a'; 100])),
    )]))
    .await;
    let client = Client::with_limits(Limits {
        max_body_bytes: 50,
        ..Limits::default()
    })
    .unwrap();
    let err = client.get(url(&server, "/big")).await.unwrap_err();
    assert!(matches!(err, NetError::BodyTooLarge), "got {err}");
}

#[tokio::test]
async fn decompression_bomb_is_rejected() {
    // About 1 MiB of zeros compresses to about 1 KiB. The decoded size is the limit that counts.
    let bomb = gzip(&vec![0u8; 1024 * 1024]);
    let server = serve(HashMap::from([(
        "/bomb",
        Some(response("200 OK", &[("Content-Encoding", "gzip")], &bomb)),
    )]))
    .await;
    let client = Client::with_limits(Limits {
        max_body_bytes: 64 * 1024,
        ..Limits::default()
    })
    .unwrap();
    let err = client.get(url(&server, "/bomb")).await.unwrap_err();
    assert!(matches!(err, NetError::BodyTooLarge), "got {err}");
}

#[tokio::test]
async fn unknown_content_coding_is_an_error() {
    let server = serve(HashMap::from([(
        "/compress",
        Some(response(
            "200 OK",
            &[("Content-Encoding", "compress")],
            b"xyz",
        )),
    )]))
    .await;
    let client = Client::new().unwrap();
    let err = client.get(url(&server, "/compress")).await.unwrap_err();
    assert!(matches!(err, NetError::UnsupportedEncoding(_)), "got {err}");
}

#[tokio::test]
async fn other_schemes_are_refused_without_a_request() {
    let client = Client::new().unwrap();
    let err = client
        .get(Url::parse("file:///etc/hostname").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, NetError::UnsupportedScheme(_)), "got {err}");
}

#[tokio::test]
async fn slow_server_hits_the_timeout() {
    let server = serve(HashMap::from([("/slow", None)])).await;
    let client = Client::with_limits(Limits {
        timeout: Duration::from_millis(200),
        ..Limits::default()
    })
    .unwrap();
    let err = client.get(url(&server, "/slow")).await.unwrap_err();
    assert!(matches!(err, NetError::Timeout), "got {err}");
}

/// Needs the network, so it is ignored by default. Run it with
/// `cargo test -p echeeweb-net -- --ignored`. It checks the real TLS path with
/// the Mozilla roots, over HTTP/2 when the server offers it.
#[tokio::test]
#[ignore]
async fn live_https_with_certificate_check() {
    let client = Client::new().unwrap();
    let r = client
        .get(Url::parse("https://www.rust-lang.org/").unwrap())
        .await
        .unwrap();
    assert!(
        r.status.is_success() || r.status.is_redirection(),
        "status {}",
        r.status
    );
    assert!(!r.body.is_empty());
}

#[tokio::test]
async fn tracker_host_is_blocked_by_default() {
    let client = Client::new().unwrap();
    let err = client
        .get(Url::parse("https://ad.doubleclick.net/ad").unwrap())
        .await
        .unwrap_err();
    assert!(
        matches!(err, NetError::Blocked(ref h) if h == "ad.doubleclick.net"),
        "got {err}"
    );
}

#[tokio::test]
async fn redirect_to_a_tracker_is_blocked_before_any_request() {
    let server = serve(HashMap::from([(
        "/go",
        Some(response(
            "302 Found",
            &[("Location", "http://ad.doubleclick.net/x")],
            b"",
        )),
    )]))
    .await;
    let client = Client::new().unwrap();
    let err = client.get(url(&server, "/go")).await.unwrap_err();
    assert!(matches!(err, NetError::Blocked(_)), "got {err}");
    // Only the first request reached the local server.
    assert_eq!(server.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn blocklist_can_be_turned_off() {
    let server = serve(HashMap::from([
        (
            "/go",
            Some(response("302 Found", &[("Location", "/done")], b"")),
        ),
        ("/done", Some(response("200 OK", &[], b"ok"))),
    ]))
    .await;
    let client = Client::with_options(echeeweb_net::Options {
        block_trackers: false,
        ..Default::default()
    })
    .unwrap();
    let r = client.get(url(&server, "/go")).await.unwrap();
    assert_eq!(r.body.as_ref(), b"ok");
}

#[tokio::test]
async fn anonymous_resources_ignore_the_cookie_jar() {
    let server = serve(HashMap::from([
        (
            "/initial",
            Some(response(
                "200 OK",
                &[("Set-Cookie", "first=1; Path=/")],
                b"",
            )),
        ),
        (
            "/anonymous",
            Some(response(
                "200 OK",
                &[("Set-Cookie", "ignored=1; Path=/")],
                b"",
            )),
        ),
        ("/next", Some(response("200 OK", &[], b""))),
    ]))
    .await;
    let client = Client::new().unwrap();
    client.get(url(&server, "/initial")).await.unwrap();
    client
        .get_anonymous(url(&server, "/anonymous"))
        .await
        .unwrap();
    client.get(url(&server, "/next")).await.unwrap();
    let requests = server.seen.lock().unwrap();
    assert!(!requests[1].contains("cookie:"));
    assert!(requests[2].contains("cookie: first=1"));
    assert!(!requests[2].contains("ignored="));
}

#[tokio::test]
async fn decodes_zstd_and_checks_the_output_limit() {
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    let body = vec![b'a'; 8_192];
    let compressed = compress_to_vec(&body[..], CompressionLevel::Fastest);
    let server = serve(HashMap::from([(
        "/zstd",
        Some(response(
            "200 OK",
            &[("Content-Encoding", "zstd")],
            &compressed,
        )),
    )]))
    .await;
    let target = url(&server, "/zstd");
    let response = Client::new().unwrap().get(target.clone()).await.unwrap();
    assert_eq!(&response.body[..], body);
    let limited = Client::with_limits(Limits {
        max_body_bytes: 4_096,
        ..Limits::default()
    })
    .unwrap();
    assert!(matches!(
        limited.get(target).await,
        Err(NetError::BodyTooLarge)
    ));
}
