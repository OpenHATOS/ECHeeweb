//! The ECHeeweb window: tabs, toolbar, address bar, status bar and the page view.

use std::time::Duration;

use echeeweb_core::{HistoryStack, PrivacySettings, normalize_url_input};
use echeeweb_engine::{WebPage, fonts};
use echeeweb_net::NetClient;
use iced::keyboard::{self, key};
use iced::widget::{
    Column, Row, Space, button, container, image, mouse_area, operation, text, text_input,
};
use iced::{Element, Length, Point, Size, Subscription, Task, Theme, mouse, time, window};
use parley::FontContext;
use url::Url;

use crate::loader::{self, Document};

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
    page: Option<WebPage>,
    frame: Option<image::Handle>,
    loading: bool,
    hover_link: Option<String>,
    pointer: Point,
}

impl Tab {
    fn new(id: u64) -> Self {
        Self {
            id,
            nonce: 0,
            title: "New tab".to_string(),
            history: HistoryStack::new(),
            page: None,
            frame: None,
            loading: false,
            hover_link: None,
            pointer: Point::ORIGIN,
        }
    }

    fn refresh_frame(&mut self) {
        if let Some(page) = self.page.as_mut() {
            let (w, h) = page.dimensions();
            let rgba = page.render_rgba().to_vec();
            self.frame = Some(image::Handle::from_rgba(w, h, rgba));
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
    client: NetClient,
    settings: PrivacySettings,
    font_ctx: FontContext,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    window: Size,
    address: String,
    address_focused: bool,
    /// Opt-in smoke test: save the first tab's frame to this PNG and exit.
    smoke_png: Option<std::path::PathBuf>,
    ticks_since_load: u32,
}

fn address_id() -> iced::widget::Id {
    iced::widget::Id::new("address-bar")
}

impl Browser {
    pub fn boot(
        runtime: tokio::runtime::Handle,
        start_url: Option<String>,
    ) -> (Self, Task<Message>) {
        let settings = PrivacySettings::default();
        let client = NetClient::new(runtime, &settings).expect("create the pure-Rust TLS client");
        let mut browser = Self {
            client,
            settings,
            font_ctx: fonts::build_font_context(),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            window: Size::new(1280.0, 900.0),
            address: String::new(),
            address_focused: false,
            smoke_png: std::env::var_os("ECHEEWEB_SMOKE_PNG").map(std::path::PathBuf::from),
            ticks_since_load: 0,
        };
        let url = start_url
            .and_then(|raw| normalize_url_input(&raw).ok())
            .unwrap_or_else(|| Url::parse(NEW_TAB_URL).expect("valid built-in URL"));
        let task = browser.open_tab(url);
        (browser, task)
    }

    fn viewport(&self) -> (u32, u32) {
        let w = self.window.width.max(64.0) as u32;
        let h = (self.window.height - CHROME_H).max(64.0) as u32;
        (w, h)
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    fn open_tab(&mut self, url: Url) -> Task<Message> {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::new(id));
        self.active = self.tabs.len() - 1;
        self.navigate(url, true)
    }

    fn navigate(&mut self, url: Url, push: bool) -> Task<Message> {
        if !matches!(url.scheme(), "http" | "https" | "file" | "echeeweb") {
            return Task::none();
        }
        let client = self.client.clone();
        let settings = self.settings.clone();
        self.address = url.to_string();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return Task::none();
        };
        tab.nonce += 1;
        tab.loading = true;
        tab.hover_link = None;
        let (tab_id, nonce) = (tab.id, tab.nonce);
        Task::perform(loader::fetch_document(client, settings, url), move |doc| {
            Message::Loaded {
                tab: tab_id,
                nonce,
                push,
                doc,
            }
        })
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
                    if let Some(tab) = self.tab_mut() {
                        tab.refresh_frame();
                    }
                }
            }
            Message::Loaded {
                tab,
                nonce,
                push,
                doc,
            } => {
                let (w, h) = self.viewport();
                let Some(pos) = self.tabs.iter().position(|t| t.id == tab) else {
                    return Task::none();
                };
                if self.tabs[pos].nonce != nonce {
                    return Task::none();
                }
                let page = loader::build_page(
                    &doc,
                    &self.client,
                    &self.settings,
                    self.font_ctx.clone(),
                    w,
                    h,
                    1.0,
                );
                let title = page.title();
                let t = &mut self.tabs[pos];
                if push {
                    t.history.push(doc.url.clone(), title.clone());
                } else {
                    t.history.set_current_title(title.clone());
                }
                t.title = title;
                t.page = Some(page);
                t.loading = false;
                t.refresh_frame();
                if pos == self.active && !self.address_focused {
                    self.address = doc.url.to_string();
                }
            }
            Message::Resized(size) => {
                self.window = size;
                let (w, h) = self.viewport();
                for tab in &mut self.tabs {
                    if let Some(page) = tab.page.as_mut() {
                        page.resize(w, h, 1.0);
                    }
                }
                if let Some(tab) = self.tab_mut() {
                    tab.refresh_frame();
                }
            }
            Message::Tick => return self.tick(),
            Message::PageMove(point) => {
                if let Some(tab) = self.tab_mut() {
                    tab.pointer = point;
                    if let Some(page) = tab.page.as_mut() {
                        page.handle_pointer_move(point.x, point.y);
                        tab.hover_link = page.hovered_link(point.x, point.y);
                    }
                }
            }
            Message::PagePress => {
                self.address_focused = false;
                if let Some(tab) = self.tab_mut() {
                    let p = tab.pointer;
                    if let Some(page) = tab.page.as_mut() {
                        page.handle_mouse_button(p.x, p.y, true);
                    }
                }
            }
            Message::PageRelease => {
                if let Some(tab) = self.tab_mut() {
                    let p = tab.pointer;
                    if let Some(page) = tab.page.as_mut() {
                        page.handle_mouse_button(p.x, p.y, false);
                    }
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
        if let Some(tab) = self.tab_mut()
            && let Some(page) = tab.page.as_mut()
        {
            page.scroll_by(dx, dy);
        }
    }

    fn tick(&mut self) -> Task<Message> {
        if self.smoke_png.is_some() {
            let loaded = self
                .tabs
                .first()
                .is_some_and(|t| t.page.is_some() && !t.loading);
            if loaded {
                self.ticks_since_load += 1;
            }
            if self.ticks_since_load > 120 {
                if let (Some(path), Some(page)) = (
                    self.smoke_png.take(),
                    self.tabs.first_mut().and_then(|t| t.page.as_mut()),
                ) {
                    match page.save_png(&path) {
                        Ok(()) => {
                            eprintln!("smoke: saved {} title={:?}", path.display(), page.title())
                        }
                        Err(err) => eprintln!("smoke: failed: {err}"),
                    }
                }
                return iced::exit();
            }
        }
        let mut navigate_to = None;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let changed = tab.page.as_mut().is_some_and(WebPage::poll_and_resolve);
            if changed {
                tab.refresh_frame();
            }
            if let Some(page) = tab.page.as_ref()
                && let Some(nav) = page.take_pending_navigations().pop()
            {
                navigate_to = Some(nav.url);
            }
        }
        match navigate_to {
            Some(url) => self.navigate(url, true),
            None => Task::none(),
        }
    }

    fn handle_key(&mut self, event: keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };
        let (_, page_h) = self.viewport();
        let page = f64::from(page_h) * 0.9;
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
            keyboard::Key::Named(key::Named::F5) => return self.update(Message::Reload),
            keyboard::Key::Named(key::Named::ArrowLeft) if modifiers.alt() => {
                return self.update(Message::Back);
            }
            keyboard::Key::Named(key::Named::ArrowRight) if modifiers.alt() => {
                return self.update(Message::Forward);
            }
            keyboard::Key::Named(key::Named::PageDown) if !self.address_focused => {
                self.scroll_active(0.0, page);
            }
            keyboard::Key::Named(key::Named::PageUp) if !self.address_focused => {
                self.scroll_active(0.0, -page);
            }
            keyboard::Key::Named(key::Named::Space) if !self.address_focused => {
                let dir = if modifiers.shift() { -page } else { page };
                self.scroll_active(0.0, dir);
            }
            keyboard::Key::Named(key::Named::ArrowDown) if !self.address_focused => {
                self.scroll_active(0.0, SCROLL_LINE);
            }
            keyboard::Key::Named(key::Named::ArrowUp) if !self.address_focused => {
                self.scroll_active(0.0, -SCROLL_LINE);
            }
            keyboard::Key::Named(key::Named::Home) if !self.address_focused => {
                self.scroll_active(0.0, -1.0e9);
            }
            keyboard::Key::Named(key::Named::End) if !self.address_focused => {
                self.scroll_active(0.0, 1.0e9);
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
                text_input("Search or enter address", &self.address)
                    .id(address_id())
                    .on_input(Message::AddressChanged)
                    .on_submit(Message::AddressSubmitted)
                    .padding(6)
                    .width(Length::Fill),
            )
            .push(text(format!("Blocked: {}", self.client.blocked_count())).size(13))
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
