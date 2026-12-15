//! Thread-local page state for the workstation window.

use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use parley::FontContext;
use url::Url;

use crate::{Document, Session, WebPage, build_page};

pub enum PageCommand {
    Navigate(Box<Document>, u64, bool),
    Resize(u32, u32),
    Pointer(f32, f32),
    Click(f32, f32, bool),
    Scroll(f64, f64),
    Key(String, bool, bool),
    SavePng(PathBuf),
    #[cfg(feature = "compat-fixtures")]
    FixtureSnapshot(PathBuf, usize),
}

#[derive(Default)]
pub struct PageUpdate {
    pub loaded: Option<(Url, String, u64, bool)>,
    pub frame: Option<(u32, u32, Vec<u8>)>,
    pub link: Option<crate::PageNavigation>,
    pub hover: Option<String>,
    pub capture_complete: bool,
    pub ready: bool,
}

pub struct Context {
    commands: mpsc::SyncSender<PageCommand>,
    updates: Arc<Mutex<PageUpdate>>,
}

impl Context {
    pub fn spawn(session: Session, fonts: FontContext, size: (u32, u32)) -> io::Result<Self> {
        let (commands, receiver) = mpsc::sync_channel(32);
        let updates = Arc::new(Mutex::new(PageUpdate::default()));
        let output = updates.clone();
        thread::Builder::new()
            .name("echeeweb-page".into())
            .stack_size(crate::PAGE_STACK_SIZE)
            .spawn(move || {
                run(receiver, output, session, fonts, size);
            })?;
        Ok(Self { commands, updates })
    }

    pub fn send(&self, command: PageCommand) -> Result<(), mpsc::TrySendError<PageCommand>> {
        self.commands.try_send(command)
    }

    pub fn take_update(&self) -> PageUpdate {
        self.updates
            .lock()
            .map(|mut update| std::mem::take(&mut *update))
            .unwrap_or_default()
    }
}

fn run(
    commands: mpsc::Receiver<PageCommand>,
    updates: Arc<Mutex<PageUpdate>>,
    session: Session,
    fonts: FontContext,
    (mut width, mut height): (u32, u32),
) {
    let mut page: Option<WebPage> = None;
    let mut hover = None;
    loop {
        let command = match commands.recv_timeout(Duration::from_millis(16)) {
            Ok(command) => Some(command),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let mut loaded = None;
        if let Some(command) = command {
            match command {
                PageCommand::Navigate(document, generation, push) => {
                    let next = session.runtime.block_on(build_page(
                        &document,
                        &session,
                        fonts.clone(),
                        width,
                        height,
                        1.0,
                    ));
                    loaded = Some((document.url, next.title(), generation, push));
                    page = Some(next);
                    hover = None;
                }
                PageCommand::Resize(w, h) => {
                    (width, height) = (w, h);
                    if let Some(page) = &mut page {
                        page.resize(w, h, 1.0);
                    }
                }
                input => {
                    if let Some(page) = &mut page {
                        match input {
                            PageCommand::Pointer(x, y) => {
                                page.handle_pointer_move(x, y);
                                hover = page.hovered_link(x, y);
                            }
                            PageCommand::Click(x, y, down) => page.handle_mouse_button(x, y, down),
                            PageCommand::Scroll(x, y) => page.scroll_by(x, y),
                            PageCommand::Key(key, shift, control) => {
                                page.press_key(&key, shift, control)
                            }
                            #[cfg(feature = "compat-fixtures")]
                            PageCommand::FixtureSnapshot(dir, tabs) => {
                                page.poll_and_resolve();
                                if let Err(error) = page
                                    .screenshot()
                                    .and_then(|png| page.fixture_snapshot(&dir, tabs, &png))
                                {
                                    eprintln!("Fixture capture: {error}");
                                }
                            }
                            PageCommand::SavePng(path) => {
                                if let Err(error) = page.save_png(&path) {
                                    eprintln!("Cannot save {}: {error}", path.display());
                                }
                                if let Ok(mut update) = updates.lock() {
                                    update.capture_complete = true;
                                }
                            }
                            PageCommand::Navigate(..) | PageCommand::Resize(..) => unreachable!(),
                        }
                    }
                }
            }
        }
        if let Some(page) = &mut page {
            let frame = page
                .poll_and_resolve()
                .then(|| (width, height, page.render_rgba().to_vec()));
            let link = page.take_pending_navigation();
            if let Ok(mut update) = updates.lock() {
                if loaded.is_some() {
                    update.loaded = loaded;
                    update.link = None;
                }
                if frame.is_some() {
                    update.frame = frame;
                }
                if link.is_some() {
                    update.link = link;
                }
                update.hover.clone_from(&hover);
                update.ready = !page.has_pending_resources();
            }
        }
    }
}
