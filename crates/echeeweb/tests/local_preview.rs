//! Exercise the public headless CLI and MCP boundary in a display-free process.

#![allow(clippy::disallowed_methods)] // The test harness starts the browser.
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
    thread,
};

fn browser() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_echeeweb"));
    command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    command
}

#[test]
fn loads_local_html_and_runs_an_opt_in_script() {
    let body = r#"<!doctype html><h1 id=target>Before</h1>
            <noscript><span id=fallback>Fallback</span></noscript>
            <script>
                const target = document.getElementById('target');
                target.setAttribute('data-path', location.pathname);
                target.textContent = document.getElementById('fallback') === null ? 'After' : 'Wrong mode';
            </script>"#;
    let (addr, server) = serve_page(body);
    let output = browser()
        .args([
            "--headless",
            "--javascript",
            "--dump-dom",
            &format!("http://{addr}/"),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains(r#"<h1 id="target" data-path="/">After</h1>"#)
    );
    server.join().unwrap();
}

#[test]
fn mcp_reads_stdio_only_when_requested_and_hides_evaluate() {
    let mut child = browser()
        .args(["--headless", "--mcp-stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.as_mut().unwrap();
    writeln!(input, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-11-25","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#).unwrap();
    writeln!(
        input,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();
    writeln!(input, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.lines().count(), 2);
    assert!(output.contains(r#""name":"screenshot""#));
    assert!(!output.contains(r#""name":"evaluate""#));

    let output = browser()
        .args(["--headless", "--dump-dom", "echeeweb://newtab"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .starts_with("<html>")
    );
}

fn serve_page(body: &'static str) -> (std::net::SocketAddr, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut request = String::new();
        let mut reader = BufReader::new(&client);
        loop {
            request.clear();
            if reader.read_line(&mut request).unwrap() == 0 || request == "\r\n" {
                break;
            }
        }
        write!(client,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()).unwrap();
    });
    (addr, server)
}

#[test]
fn exception_does_not_delay_promise_until_after_the_next_script() {
    let (addr, server) = serve_page(include_str!("fixtures/checkpoint.html"));
    let output = browser()
        .args([
            "--headless",
            "--javascript",
            "--dump-dom",
            &format!("http://{addr}/"),
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("checkpoint-test"), "{stderr}");
    let dom = String::from_utf8(output.stdout).unwrap();
    assert!(
        dom.contains(r#"<p id="trace">start-throw-job-next</p>"#),
        "{dom}"
    );
    server.join().unwrap();
}
