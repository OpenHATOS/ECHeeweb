//! The ECHeeweb window: tabs, toolbar, address bar, status bar and the page view.

use std::time::Duration;

use crate::normalize_url_input;
use echeeweb_engine::{Context, Document, HistoryStack, PageCommand, Session, build_font_context};
use iced::keyboard::{self, key};
use iced::widget::{
    Column, Row, Space, button, container, image, mouse_area, operation, text, text_input,
};
use iced::{Element, Length, Point, Size, Subscription, Task, Theme, mouse, time, window};
use parley::FontContext;
use url::Url;

const TAB_BAR_H: f32 = 38.0;
const TOOLBAR_H: f32 = 46.0;
const STATUS_H: f32 = 24.0;
const CHROME_H: f32 = TAB_BAR_H + TOOLBAR_H + STATUS_H;
const SCROLL_LINE: f64 = 56.0;
const NEW_TAB_URL: &str = "echeeweb://newtab";

struct Tab {
    id: u64,
    nonce: u64,
    title: String,
    history: HistoryStack,
    context: Context,
    pending_document: Option<(Box<Document>, u64, bool)>,
    pending_load: Option<iced::task::Handle>,
    frame: Option<image::Handle>,
    loading: bool,
    hover_link: Option<String>,
    pointer: Point,
}

impl Tab {
    fn new(id: u64, context: Context) -> Self {
        Self {
            id,
            nonce: 0,
            title: "New tab".to_string(),
            history: HistoryStack::new(),
            context,
            pending_document: None,
            pending_load: None,
            frame: None,
            loading: false,
            hover_link: None,
            pointer: Point::ORIGIN,
        }
    }

    fn send(&self, command: PageCommand) {
        let _ = self.context.send(command);
    }

    fn submit_pending(&mut self) {
        if let Some((document, nonce, push)) = self.pending_document.take()
            && let Err(std::sync::mpsc::TrySendError::Full(PageCommand::Navigate(doc, nonce, push))) =
                self.context
                    .send(PageCommand::Navigate(document, nonce, push))
        {
            self.pending_document = Some((doc, nonce, push));
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    AddressChanged(String),
    AddressSubmitted,
    FocusAddress,
    Back,
    Forward,
    Reload,
    NewTab,
    CloseTab(u64),
    SelectTab(u64),
    OpenSettings,
    Loaded {
        tab: u64,
        nonce: u64,
        push: bool,
        doc: Document,
    },
    Tick,
    Resized(Size),
    PageMove(Point),
    PagePress,
    PageRelease,
    PageScroll(mouse::ScrollDelta),
    Key(keyboard::Event),
}

pub struct Browser {
    session: Session,
    font_ctx: FontContext,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    window: Size,
    address: String,
    address_focused: bool,
    /// Opt-in smoke test: save the first tab's frame to this PNG and exit.
    smoke_png: Option<std::path::PathBuf>,
    waiting_for_smoke: bool,
}

fn address_id() -> iced::widget::Id {
    iced::widget::Id::new("address-bar")
}

impl Browser {
    pub fn boot(
        runtime: tokio::runtime::Handle,
        start_url: Option<String>,
        javascript: bool,
    ) -> (Self, Task<Message>) {
        let session = Session::new(runtime, true)
            .expect("create the pure-Rust TLS client")
            .with_javascript(javascript);
        let mut browser = Self {
            session,
            font_ctx: build_font_context(),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            window: Size::new(1280.0, 900.0),
            address: String::new(),
            address_focused: false,
            smoke_png: std::env::var_os("ECHEEWEB_SMOKE_PNG").map(std::path::PathBuf::from),
            waiting_for_smoke: false,
        };
        let url = start_url
            .and_then(|raw| normalize_url_input(&raw).ok())
            .unwrap_or_else(|| Url::parse(NEW_TAB_URL).expect("valid built-in URL"));
        let task = browser.open_tab(url);
        (browser, task)
    }

    fn viewport(&self) -> (u32, u32) {
        let w = self.window.width.clamp(64.0, 4096.0) as u32;
        let h = (self.window.height - CHROME_H).clamp(64.0, 4096.0) as u32;
        (w, h)
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    fn open_tab(&mut self, url: Url) -> Task<Message> {
        if self.tabs.len() >= 16 {
            return Task::none();
        }
        let context =
            match Context::spawn(self.session.clone(), self.font_ctx.clone(), self.viewport()) {
                Ok(context) => context,
                Err(error) => {
                    eprintln!("Cannot open tab: {error}");
                    return Task::none();
                }
            };
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::new(id, context));
        self.active = self.tabs.len() - 1;
        self.navigate(url, true)
    }

    fn navigate(&mut self, url: Url, push: bool) -> Task<Message> {
        if !matches!(url.scheme(), "http" | "https" | "echeeweb") {
            return Task::none();
        }
        let session = self.session.clone();
        self.address = url.to_string();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return Task::none();
        };
        tab.nonce += 1;
        tab.pending_document = None;
        tab.loading = true;
        tab.hover_link = None;
        let (tab_id, nonce) = (tab.id, tab.nonce);
        let (load, handle) = Task::perform(
            async move { session.load_for_window(url).await },
            move |doc| Message::Loaded {
                tab: tab_id,
                nonce,
                push,
                doc,
            },
        )
        .abortable();
        tab.pending_load = Some(handle.abort_on_drop());
        load
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AddressChanged(value) => {
                self.address = value;
                self.address_focused = true;
            }
            Message::AddressSubmitted => {
                self.address_focused = false;
                if let Ok(url) = normalize_url_input(&self.address) {
                    return self.navigate(url, true);
                }
            }
            Message::FocusAddress => {
                self.address_focused = true;
                return Task::batch([
                    operation::focus(address_id()),
                    operation::select_all(address_id()),
                ]);
            }
            Message::Back => {
                let target = self
                    .tab_mut()
                    .and_then(|t| t.history.go_back().map(|e| e.url.clone()));
                if let Some(url) = target {
                    return self.navigate(url, false);
                }
            }
            Message::Forward => {
                let target = self
                    .tab_mut()
                    .and_then(|t| t.history.go_forward().map(|e| e.url.clone()));
                if let Some(url) = target {
                    return self.navigate(url, false);
                }
            }
            Message::Reload => {
                let target = self
                    .tab_mut()
                    .and_then(|t| t.history.current().map(|e| e.url.clone()));
                if let Some(url) = target {
                    return self.navigate(url, false);
                }
            }
            Message::NewTab => {
                let url = Url::parse(NEW_TAB_URL).expect("valid built-in URL");
                let open = self.open_tab(url);
                return Task::batch([open, self.update(Message::FocusAddress)]);
            }
            Message::OpenSettings => {
                let url = Url::parse("echeeweb://settings").expect("valid built-in URL");
                return self.open_tab(url);
            }
            Message::CloseTab(id) => {
                if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                    self.tabs.remove(pos);
                    if self.tabs.is_empty() {
                        return iced::exit();
                    }
                    if self.active >= self.tabs.len() {
                        self.active = self.tabs.len() - 1;
                    } else if pos < self.active {
                        self.active -= 1;
                    }
                    self.sync_address();
                }
            }
            Message::SelectTab(id) => {
                if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                    self.active = pos;
                    self.sync_address();
                }
            }
            Message::Loaded {
                tab,
                nonce,
                push,
                doc,
            } => {
                if let Some(tab) = self
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab && t.nonce == nonce)
                {
                    tab.pending_load = None;
                    tab.pending_document = Some((Box::new(doc), nonce, push));
                    tab.submit_pending();
                }
            }
            Message::Resized(size) => {
                self.window = size;
                let (w, h) = self.viewport();
                for tab in &self.tabs {
                    tab.send(PageCommand::Resize(w, h));
                }
            }
            Message::Tick => return self.tick(),
            Message::PageMove(point) => {
                if let Some(tab) = self.tab_mut() {
                    tab.pointer = point;
                    tab.send(PageCommand::Pointer(point.x, point.y));
                }
            }
            Message::PagePress => {
                self.address_focused = false;
                if let Some(tab) = self.tab_mut() {
                    let p = tab.pointer;
                    tab.send(PageCommand::Click(p.x, p.y, true));
                }
            }
            Message::PageRelease => {
                if let Some(tab) = self.tab_mut() {
                    let p = tab.pointer;
                    tab.send(PageCommand::Click(p.x, p.y, false));
                }
            }
            Message::PageScroll(delta) => {
                let (dx, dy) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => {
                        (f64::from(x) * SCROLL_LINE, f64::from(y) * SCROLL_LINE)
                    }
                    mouse::ScrollDelta::Pixels { x, y } => (f64::from(x), f64::from(y)),
                };
                self.scroll_active(-dx, -dy);
            }
            Message::Key(event) => return self.handle_key(event),
        }
        Task::none()
    }

    fn sync_address(&mut self) {
        if let Some(tab) = self.tabs.get(self.active)
            && let Some(entry) = tab.history.current()
        {
            self.address = entry.url.to_string();
        }
    }

    fn scroll_active(&mut self, dx: f64, dy: f64) {
        if let Some(tab) = self.tab_mut() {
            tab.send(PageCommand::Scroll(dx, dy));
        }
    }

    fn tick(&mut self) -> Task<Message> {
        let mut navigate_to = None;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            tab.submit_pending();
            let update = tab.context.take_update();
            if let Some((url, title, nonce, push)) = update.loaded
                && nonce == tab.nonce
            {
                if push {
                    tab.history.push(url.clone(), title.clone());
                } else {
                    tab.history.replace_current(url.clone(), title.clone());
                }
                tab.title = title;
                tab.loading = false;
                if index == self.active && !self.address_focused {
                    self.address = url.to_string();
                }
            }
            if !tab.loading {
                if let Some((width, height, rgba)) = update.frame {
                    tab.frame = Some(image::Handle::from_rgba(width, height, rgba));
                }
                tab.hover_link = update.hover;
                if index == self.active {
                    navigate_to = update.link;
                }
            }
            if index == 0 && update.capture_complete && self.waiting_for_smoke {
                return iced::exit();
            }
            if index == 0
                && tab.frame.is_some()
                && update.ready
                && let Some(path) = self.smoke_png.take()
            {
                tab.send(PageCommand::SavePng(path));
                self.waiting_for_smoke = true;
            }
        }
        match navigate_to {
            Some(navigation) => self.navigate(navigation.url, !navigation.replace),
            None => Task::none(),
        }
    }

    fn handle_key(&mut self, event: keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };
        match key.as_ref() {
            keyboard::Key::Character("l") if modifiers.command() => {
                return self.update(Message::FocusAddress);
            }
            keyboard::Key::Character("t") if modifiers.command() => {
                return self.update(Message::NewTab);
            }
            keyboard::Key::Character("w") if modifiers.command() => {
                let id = self.tabs.get(self.active).map(|t| t.id);
                if let Some(id) = id {
                    return self.update(Message::CloseTab(id));
                }
            }
            keyboard::Key::Character("r") if modifiers.command() => {
                return self.update(Message::Reload);
            }
            #[cfg(feature = "compat-fixtures")]
            keyboard::Key::Named(key::Named::F8)
                if let Some(dir) = std::env::var_os("ECHEEWEB_FIXTURE_CAPTURE") =>
            {
                if let Some(tab) = self.tabs.get(self.active)
                    && !tab.loading
                    && tab.frame.is_some()
                {
                    tab.send(PageCommand::FixtureSnapshot(dir.into(), self.tabs.len()));
                } else {
                    // Only a declined capture can be retried before publication.
                    let _ = std::fs::write(std::path::Path::new(&dir).join("busy"), []);
                }
                return Task::none();
            }
            keyboard::Key::Named(key::Named::F5) => return self.update(Message::Reload),
            keyboard::Key::Named(key::Named::ArrowLeft) if modifiers.alt() => {
                return self.update(Message::Back);
            }
            keyboard::Key::Named(key::Named::ArrowRight) if modifiers.alt() => {
                return self.update(Message::Forward);
            }
            key if !self.address_focused
                && let Some(tab) = self.tabs.get(self.active) =>
            {
                let value = match key {
                    keyboard::Key::Character(text) => text.to_owned(),
                    keyboard::Key::Named(key::Named::Space) => " ".into(),
                    keyboard::Key::Named(named) => format!("{named:?}"),
                    keyboard::Key::Unidentified => return Task::none(),
                };
                tab.send(PageCommand::Key(
                    value,
                    modifiers.shift(),
                    modifiers.control(),
                ));
            }
            _ => {}
        }
        Task::none()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            time::every(Duration::from_millis(33)).map(|_| Message::Tick),
            window::resize_events().map(|(_, size)| Message::Resized(size)),
            keyboard::listen().map(Message::Key),
        ])
    }

    pub fn title(&self) -> String {
        match self.tabs.get(self.active) {
            Some(tab) => format!("{} - ECHeeweb", tab.title),
            None => "ECHeeweb".to_string(),
        }
    }

    pub fn theme(&self) -> Theme {
        Theme::Light
    }

    pub fn view(&self) -> Element<'_, Message> {
        let mut tabs = Row::new().spacing(4).padding([4, 6]);
        for tab in &self.tabs {
            let mut label = tab.title.clone();
            if label.chars().count() > 22 {
                label = label.chars().take(21).collect::<String>() + "...";
            }
            let is_active = self.tabs.get(self.active).is_some_and(|t| t.id == tab.id);
            let select = button(text(label).size(14))
                .on_press(Message::SelectTab(tab.id))
                .style(if is_active {
                    button::primary
                } else {
                    button::secondary
                });
            let close = button(text("x").size(14))
                .on_press(Message::CloseTab(tab.id))
                .style(button::text);
            tabs = tabs.push(Row::new().push(select).push(close));
        }
        tabs = tabs.push(
            button(text("+").size(14))
                .on_press(Message::NewTab)
                .style(button::secondary),
        );
        let tab_bar = container(tabs)
            .height(Length::Fixed(TAB_BAR_H))
            .width(Length::Fill);

        let active = self.tabs.get(self.active);
        let can_back = active.is_some_and(|t| t.history.can_go_back());
        let can_forward = active.is_some_and(|t| t.history.can_go_forward());
        let nav_button = |label: &'static str, msg: Message, enabled: bool| {
            let b = button(text(label).size(15));
            if enabled { b.on_press(msg) } else { b }
        };
        let loading = active.is_some_and(|t| t.loading);
        let toolbar = Row::new()
            .spacing(6)
            .padding([6, 8])
            .align_y(iced::Alignment::Center)
            .push(nav_button("<", Message::Back, can_back))
            .push(nav_button(">", Message::Forward, can_forward))
            .push(nav_button(
                if loading { "..." } else { "Reload" },
                Message::Reload,
                true,
            ))
            .push(
                text_input("Enter an address", &self.address)
                    .id(address_id())
                    .on_input(Message::AddressChanged)
                    .on_submit(Message::AddressSubmitted)
                    .padding(6)
                    .width(Length::Fill),
            )
            .push(text(format!("Blocked: {}", self.session.blocked_count())).size(13))
            .push(nav_button("Settings", Message::OpenSettings, true));
        let toolbar = container(toolbar)
            .height(Length::Fixed(TOOLBAR_H))
            .width(Length::Fill);

        let (view_w, view_h) = self.viewport();
        let page_view: Element<'_, Message> = match active.and_then(|t| t.frame.as_ref()) {
            Some(handle) => {
                let interaction = if active.is_some_and(|t| t.hover_link.is_some()) {
                    mouse::Interaction::Pointer
                } else {
                    mouse::Interaction::Idle
                };
                mouse_area(
                    image(handle.clone())
                        .width(Length::Fixed(view_w as f32))
                        .height(Length::Fixed(view_h as f32))
                        .filter_method(image::FilterMethod::Nearest),
                )
                .on_move(Message::PageMove)
                .on_press(Message::PagePress)
                .on_release(Message::PageRelease)
                .on_scroll(Message::PageScroll)
                .interaction(interaction)
                .into()
            }
            None => Space::new().into(),
        };
        let page_area = container(page_view)
            .width(Length::Fill)
            .height(Length::Fixed(view_h as f32))
            .clip(true);

        let status_text = match active {
            Some(t) if t.loading => "Loading...".to_string(),
            Some(t) => t.hover_link.clone().unwrap_or_default(),
            None => String::new(),
        };
        let status = container(text(status_text).size(13))
            .padding([3, 8])
            .height(Length::Fixed(STATUS_H))
            .width(Length::Fill);

        Column::new()
            .push(tab_bar)
            .push(toolbar)
            .push(page_area)
            .push(status)
            .into()
    }
}
