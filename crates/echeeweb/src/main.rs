//! ECHeeweb: a free, open-source, private web browser.
//!
//! Usage:
//!   echeeweb [URL]                       open the browser window
//!   echeeweb --screenshot URL OUT [W H [SCROLL_Y]]
//!                                        load URL without a window, write a PNG, exit
//!   echeeweb --version

mod app;
mod loader;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use echeeweb_core::{PrivacySettings, normalize_url_input};
use echeeweb_engine::fonts;
use echeeweb_net::NetClient;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("echeeweb {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--screenshot") => {
            let (Some(url), Some(out)) = (args.get(1), args.get(2)) else {
                eprintln!("usage: echeeweb --screenshot URL OUT.png [WIDTH HEIGHT [SCROLL_Y]]");
                return ExitCode::from(2);
            };
            let width = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(1280);
            let height = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(900);
            let scroll = args.get(5).and_then(|v| v.parse().ok()).unwrap_or(0.0);
            match screenshot(url, Path::new(out), width, height, scroll) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("echeeweb: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(flag) if flag.starts_with("--") => {
            eprintln!("echeeweb: unknown option {flag}");
            ExitCode::from(2)
        }
        _ => match run_window(args.first().cloned()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("echeeweb: {err}");
                ExitCode::FAILURE
            }
        },
    }
}

fn run_window(start_url: Option<String>) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let handle = runtime.handle().clone();
    // The runtime must outlive the window, because pages spawn fetches on it.
    let _guard = runtime.enter();
    iced::application(
        move || app::Browser::boot(handle.clone(), start_url.clone()),
        app::Browser::update,
        app::Browser::view,
    )
    .title(app::Browser::title)
    .theme(app::Browser::theme)
    .subscription(app::Browser::subscription)
    .window_size(iced::Size::new(1280.0, 900.0))
    .run()
    .map_err(|e| e.to_string())
}

fn screenshot(
    raw_url: &str,
    out: &Path,
    width: u32,
    height: u32,
    scroll_y: f64,
) -> Result<(), String> {
    let url = normalize_url_input(raw_url).map_err(|e| e.to_string())?;
    let settings = PrivacySettings::default();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let client = NetClient::new(rt.handle().clone(), &settings).map_err(|e| e.to_string())?;
    rt.block_on(async {
        let doc = loader::fetch_document(client.clone(), settings.clone(), url).await;
        let mut page = loader::build_page(
            &doc,
            &client,
            &settings,
            fonts::build_font_context(),
            width,
            height,
            1.0,
        );
        loader::settle(&mut page, Duration::from_secs(30)).await;
        if scroll_y > 0.0 {
            page.scroll_by(0.0, scroll_y);
            page.poll_and_resolve();
        }
        eprintln!(
            "loaded {} title={:?} blocked_trackers={} js={}",
            doc.url,
            page.title(),
            client.blocked_count(),
            page.js_backend_name()
        );
        page.save_png(out).map_err(|e| e.to_string())
    })
}
