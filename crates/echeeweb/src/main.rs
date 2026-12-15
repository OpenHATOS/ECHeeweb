//! Workstation window and display-free command-line browser.

#[cfg(feature = "gui")]
mod app;

use std::{path::PathBuf, process::ExitCode, time::Duration};

use echeeweb_engine::{Session, build_font_context, build_page, settle};
use url::Url;

const HELP: &str = "Usage: echeeweb [URL]\n       echeeweb --headless [--javascript] [--no-tracker-blocking] [--window-size W,H] [--screenshot FILE] [--dump-dom] URL\n       echeeweb --headless --bidi PORT\n       echeeweb --headless --mcp-stdio [--mcp-allow-script]";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, error)) => {
            eprintln!("echeeweb: {error}");
            ExitCode::from(code)
        }
    }
}

fn run(args: Vec<String>) -> Result<(), (u8, String)> {
    #[cfg(feature = "compat-fixtures")]
    let args = if args.first().is_some_and(|s| s == "--compat-backend") {
        let name = args
            .get(1)
            .ok_or((1, "Missing fixture backend".to_owned()))?;
        echeeweb_engine::select_fixture_backend(name).map_err(|msg| (1, msg.to_owned()))?;
        args.into_iter().skip(2).collect::<Vec<_>>()
    } else {
        args
    };
    match args.as_slice() {
        [] => return run_window(None, false).map_err(|error| (1, error)),
        [flag] if matches!(flag.as_str(), "--version" | "-V") => {
            println!("echeeweb {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        [flag] if matches!(flag.as_str(), "--help" | "-h") => {
            println!("{HELP}");
            return Ok(());
        }
        [mode, flag, port] if mode == "--headless" && flag == "--bidi" => {
            let port = port
                .parse::<u16>()
                .map_err(|_| (1, "Invalid loopback port".into()))?;
            return on_page_thread(move || runtime()?.block_on(echeeweb_bidi::serve(port)))
                .map_err(|error| (1, error));
        }
        [mode, flag] | [mode, flag, _] if mode == "--headless" && flag == "--mcp-stdio" => {
            let allow_script = match args.get(2).map(String::as_str) {
                None => false,
                Some("--mcp-allow-script") => true,
                _ => return Err((1, HELP.into())),
            };
            return on_page_thread(move || runtime()?.block_on(echeeweb_mcp::serve(allow_script)))
                .map_err(|error| (1, error));
        }
        [flag] | [flag, _] if flag == "--javascript" => {
            if args.get(1).is_some_and(|value| value.starts_with('-')) {
                return Err((1, HELP.into()));
            }
            return run_window(args.get(1).cloned(), true).map_err(|error| (1, error));
        }
        [url] if !url.starts_with('-') => {
            return run_window(Some(url.clone()), false).map_err(|error| (1, error));
        }
        _ => {}
    }

    let mut options = Capture::default();
    let usage = || (1, HELP.to_owned());
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("--headless") => {
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--screenshot" if options.output.is_none() => {
                        options.output = Some(args.next().ok_or_else(usage)?.into())
                    }
                    "--dump-dom" => options.dump = true,
                    "--javascript" => options.javascript = true,
                    "--no-tracker-blocking" => options.block_trackers = false,
                    "--window-size" => {
                        let size = args.next().ok_or_else(usage)?;
                        let (width, height) = size.split_once(',').ok_or_else(usage)?;
                        options.width = width.parse().map_err(|_| usage())?;
                        options.height = height.parse().map_err(|_| usage())?;
                    }
                    _ if !arg.starts_with('-') && options.url.is_empty() => options.url = arg,
                    _ => return Err(usage()),
                }
            }
        }
        Some("--screenshot") => {
            options.url = args.next().ok_or_else(usage)?;
            options.output = Some(args.next().ok_or_else(usage)?.into());
            if let Some(width) = args.next() {
                options.width = width.parse().map_err(|_| usage())?;
                options.height = args
                    .next()
                    .ok_or_else(usage)?
                    .parse()
                    .map_err(|_| usage())?;
                if let Some(scroll) = args.next() {
                    options.scroll = scroll.parse().map_err(|_| usage())?;
                }
            }
            if args.next().is_some() {
                return Err(usage());
            }
        }
        _ => return Err(usage()),
    }
    if options.url.is_empty()
        || !(1..=4096).contains(&options.width)
        || !(1..=4096).contains(&options.height)
        || !options.scroll.is_finite()
    {
        return Err(usage());
    }
    std::thread::Builder::new()
        .name("echeeweb-headless".into())
        .stack_size(echeeweb_engine::PAGE_STACK_SIZE)
        .spawn(move || options.run())
        .map_err(|error| (1, error.to_string()))?
        .join()
        .map_err(|_| (1, "Headless page thread failed".into()))?
}

fn normalize_url_input(raw: &str) -> Result<Url, url::ParseError> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "about:blank" {
        return Url::parse("echeeweb://newtab");
    }
    if let Some(host) = raw.strip_prefix("//") {
        return Url::parse(&format!("https://{host}"));
    }
    if raw.contains("://") || raw.starts_with("data:") {
        return Url::parse(raw);
    }
    Url::parse(&format!("https://{raw}"))
}

struct Capture {
    url: String,
    output: Option<PathBuf>,
    dump: bool,
    javascript: bool,
    block_trackers: bool,
    width: u32,
    height: u32,
    scroll: f64,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            url: String::new(),
            output: None,
            dump: false,
            javascript: false,
            block_trackers: true,
            width: 1280,
            height: 900,
            scroll: 0.0,
        }
    }
}

impl Capture {
    fn run(self) -> Result<(), (u8, String)> {
        let url = normalize_url_input(&self.url).map_err(|error| (1, error.to_string()))?;
        let runtime = runtime().map_err(|error| (1, error))?;
        let session = Session::new(runtime.handle().clone(), self.block_trackers)
            .map_err(|error| (2, error.to_string()))?
            .with_javascript(self.javascript);
        runtime.block_on(async {
            let timeout = Duration::from_secs(30);
            let document = tokio::time::timeout(timeout, session.load(url))
                .await
                .map_err(|error| (3, error.to_string()))?
                .map_err(|error| (2, error.to_string()))?;
            let mut page = build_page(
                &document,
                &session,
                build_font_context(),
                self.width,
                self.height,
                1.0,
            )
            .await;
            settle(&mut page, timeout)
                .await
                .map_err(|error| (3, error.to_string()))?;
            if self.scroll != 0.0 {
                page.scroll_by(0.0, self.scroll);
            }
            if let Some(output) = self.output {
                page.save_png(&output)
                    .map_err(|error| (1, error.to_string()))?;
            }
            if self.dump {
                println!("{}", page.dump_dom());
            }
            Ok(())
        })
    }
}

fn on_page_thread(
    task: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("echeeweb-automation".into())
        .stack_size(echeeweb_engine::PAGE_STACK_SIZE)
        .spawn(task)
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Automation page thread failed".to_owned())?
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| error.to_string())
}

#[cfg(feature = "gui")]
fn run_window(start_url: Option<String>, javascript: bool) -> Result<(), String> {
    let runtime = runtime()?;
    let handle = runtime.handle().clone();
    let _guard = runtime.enter();
    iced::application(
        move || app::Browser::boot(handle.clone(), start_url.clone(), javascript),
        app::Browser::update,
        app::Browser::view,
    )
    .title(app::Browser::title)
    .theme(app::Browser::theme)
    .subscription(app::Browser::subscription)
    .window_size(iced::Size::new(1280.0, 900.0))
    .run()
    .map_err(|error| error.to_string())
}

#[cfg(not(feature = "gui"))]
fn run_window(_: Option<String>, _: bool) -> Result<(), String> {
    Err("This build requires --headless".into())
}
