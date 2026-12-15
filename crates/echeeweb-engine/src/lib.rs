//! ECHeeweb rendering engine: wraps Servo/Blitz components (`html5ever`,
//! `stylo`, `taffy`, `parley` with `harfrust` + `skrifa`, `blitz-paint`, and
//! `anyrender_vello_cpu`) behind a clean page abstraction.

mod automation;
mod context;
mod history;
mod load;
mod script;

// Boa recursively parses nested page scripts before VM limits apply.
pub const PAGE_STACK_SIZE: usize = 64 * 1024 * 1024;

pub use automation::{Browser, ContextInfo};
pub use context::{Context, PageCommand};
pub use echeeweb_fonts::build_font_context;
pub use echeeweb_js::ScriptValue;
pub use history::HistoryStack;
pub use load::{Document, Session, build_page, settle};
#[cfg(feature = "compat-fixtures")]
pub use script::select_fixture_backend;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use std::{cell::RefCell, path::Path, rc::Rc};

use blitz_dom::{BaseDocument, Document as _, DocumentConfig};
use blitz_html::{DocumentHtmlParser, HtmlDocument, HtmlProvider};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent,
    BlitzWheelPhase, BlitzWheelSource, KeyState, MouseEventButton, MouseEventButtons,
    PointerCoords, UiEvent, UiEventData,
};
use blitz_traits::navigation::{NavigationOptions, NavigationProvider};
use blitz_traits::net::NetProvider;
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use blitz_traits::time::Timestamp;
use echeeweb_paint::CpuFrame;
use html5ever::tendril::TendrilSink;
use keyboard_types::Modifiers;
use parley::FontContext;
use url::Url;

/// A top-level navigation request from the active document.
pub struct PageNavigation {
    pub url: Url,
    pub replace: bool,
}

#[derive(Default)]
struct NavigationSink {
    pending: Mutex<Option<PageNavigation>>,
}

impl NavigationProvider for NavigationSink {
    fn navigate_to(&self, options: NavigationOptions) {
        if options.method == http::Method::GET {
            self.queue(options.url, false);
        }
    }
}

impl NavigationSink {
    fn queue(&self, url: Url, replace: bool) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = Some(PageNavigation { url, replace });
        }
    }
}

/// Captures redraw requests from the document.
#[derive(Default)]
struct ShellSink {
    dirty: AtomicBool,
}

impl ShellProvider for ShellSink {
    fn request_redraw(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }
}

/// A loaded, laid-out, CPU-rendered web page.
pub struct WebPage {
    url: Url,
    doc: Rc<RefCell<BaseDocument>>,
    realm: Option<echeeweb_js::Realm>,
    frame: CpuFrame,
    resources: Arc<load::Resources>,
    width: u32,
    height: u32,
    scale: f32,
    created_at: Instant,
    #[cfg(feature = "compat-fixtures")]
    fixture_generation: u64,
    #[cfg(feature = "compat-fixtures")]
    fixture_status: u16,
    nav_sink: Arc<NavigationSink>,
    shell_sink: Arc<ShellSink>,
}

impl Drop for WebPage {
    fn drop(&mut self) {
        self.resources.close();
    }
}

impl WebPage {
    /// Parse an HTML document, start async subresource fetches through
    /// `net_provider`, and perform the initial style/layout pass.
    #[allow(clippy::too_many_arguments)]
    pub fn from_html(
        url: Url,
        html: &str,
        width: u32,
        height: u32,
        scale: f32,
        net_provider: Arc<dyn NetProvider>,
        font_ctx: FontContext,
        javascript: bool,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let scale = if scale <= 0.0 { 1.0 } else { scale };

        let nav_sink = Arc::new(NavigationSink::default());
        let shell_sink = Arc::new(ShellSink::default());

        let viewport = Viewport::new(width, height, scale, ColorScheme::Light);
        let config = DocumentConfig {
            viewport: Some(viewport),
            base_url: Some(url.to_string()),
            net_provider: Some(net_provider),
            navigation_provider: Some(nav_sink.clone()),
            shell_provider: Some(shell_sink.clone()),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            font_ctx: Some(font_ctx),
            ..DocumentConfig::default()
        };

        let mut doc = if javascript {
            let mut doc = BaseDocument::new(config);
            {
                let mut mutator = doc.mutate();
                let parser = DocumentHtmlParser::new(&mut mutator);
                let options = html5ever::ParseOpts {
                    tree_builder: html5ever::tree_builder::TreeBuilderOpts {
                        scripting_enabled: true,
                        drop_doctype: true,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                html5ever::parse_document(parser, options).one(html);
            }
            doc
        } else {
            HtmlDocument::from_html(html, config).into_inner()
        };
        doc.resolve_and_settle(Timestamp::ZERO, None);

        let frame = CpuFrame::new(width, height);

        let page = Self {
            url,
            doc: Rc::new(RefCell::new(doc)),
            realm: None,
            frame,
            resources: Arc::default(),
            width,
            height,
            scale,
            created_at: Instant::now(),
            #[cfg(feature = "compat-fixtures")]
            fixture_status: 0,
            #[cfg(feature = "compat-fixtures")]
            fixture_generation: {
                use std::sync::atomic::{AtomicU64, Ordering};
                static NEXT: AtomicU64 = AtomicU64::new(1);
                NEXT.fetch_add(1, Ordering::Relaxed)
            },
            nav_sink,
            shell_sink,
        };
        page.shell_sink.dirty.store(true, Ordering::Relaxed);
        page
    }

    async fn start_scripts(&mut self, session: &Session) {
        let host = Rc::new(script::ScriptHost {
            document: self.doc.clone(),
            url: self.url.clone(),
            navigations: self.nav_sink.clone(),
        });
        let Ok(mut realm) = script::new_realm(host) else {
            return;
        };
        let mut scripts: Vec<_> = {
            let doc = self.doc.borrow();
            doc.query_selector_all("script")
                .unwrap_or_default()
                .iter()
                .filter_map(|&id| doc.get_node(id))
                .filter_map(|node| {
                    let element = node.element_data()?;
                    let attr = |name| element.attr(name);
                    let classic = attr(blitz_dom::local_name!("type")).is_none_or(|kind| {
                        matches!(
                            kind.trim(),
                            "" | "text/javascript" | "application/javascript"
                        )
                    });
                    if !classic {
                        return None;
                    }
                    let source = attr(blitz_dom::local_name!("src"));
                    let defer = source.is_some() && attr(blitz_dom::local_name!("defer")).is_some();
                    Some((
                        defer,
                        source.map(str::to_owned),
                        source.is_none().then(|| node.text_content()),
                    ))
                })
                .take(32)
                .collect()
        };
        scripts.sort_by_key(|(deferred, _, _)| *deferred);
        let task = async {
            for (_, url, inline) in scripts {
                let source = match (url, inline) {
                    (Some(url), _) => {
                        let Ok(url) = self.url.join(&url) else {
                            continue;
                        };
                        match session.script_source(url).await {
                            Ok(source) => source,
                            Err(error) => {
                                eprintln!("Page script: {error}");
                                continue;
                            }
                        }
                    }
                    (_, Some(source)) => source,
                    _ => continue,
                };
                if let Err(error) = realm.evaluate_script(&source) {
                    eprintln!("Page script: {error}");
                }
            }
        };
        if tokio::time::timeout(std::time::Duration::from_secs(5), task)
            .await
            .is_err()
        {
            eprintln!("Page script loading timed out");
        }
        self.realm = Some(realm);
        self.poll_and_resolve();
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    fn now(&self) -> Timestamp {
        Timestamp::from_duration(self.created_at.elapsed())
    }

    #[must_use]
    pub fn url(&self) -> &Url {
        &self.url
    }

    #[must_use]
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    #[cfg(feature = "compat-fixtures")]
    fn fixture_snapshot(
        &self,
        dir: &std::path::Path,
        tabs: usize,
        png: &[u8],
    ) -> std::io::Result<()> {
        publish_fixture(dir, |pending| {
            if std::env::var_os("ECHEEWEB_FIXTURE_LAYOUT").is_some() {
                std::fs::write(
                    pending.join("generation"),
                    self.fixture_generation.to_string(),
                )?;
                std::fs::write(pending.join("status"), self.fixture_status.to_string())?;
                std::fs::write(pending.join("layout"), self.fixture_layout())?;
            }
            std::fs::write(pending.join("dom.html"), self.dump_dom())?;
            std::fs::write(pending.join("url"), self.url().as_str())?;
            std::fs::write(pending.join("paint.png"), png)?;
            std::fs::write(pending.join("tabs"), tabs.to_string())
        })
    }

    /// Test-only viewport geometry. Match controls by tag and tree order.
    /// Only a hit on the element or its descendant can authorize a click.
    #[cfg(feature = "compat-fixtures")]
    fn fixture_layout(&self) -> String {
        use std::fmt::Write;
        let doc = self.doc.borrow();
        let scroll = doc.viewport_scroll();
        let mut output = format!("{}\n", scroll.y);
        for tag in [
            "a", "button", "summary", "input", "textarea", "h1", "h2", "h3", "pre", "code", "p",
            "article", "dialog", "table", "section",
        ] {
            let Ok(nodes) = doc.query_selector_all(tag) else {
                continue;
            };
            for (index, id) in nodes.into_iter().take(4096).enumerate() {
                let Some(r) = doc.get_client_bounding_rect(id) else {
                    continue;
                };
                if r.width <= 0.0 || r.height <= 0.0 {
                    continue;
                }
                let x = (r.x.max(0.0) + (r.x + r.width).min(f64::from(self.width))) * 0.5;
                let y = (r.y.max(0.0) + (r.y + r.height).min(f64::from(self.height))) * 0.5;
                // Use the exact integer point sent to the input adapter.
                let (x, y) = (x.floor(), y.floor());
                let mut hit = false;
                if x >= r.x
                    && y >= r.y
                    && x < r.x + r.width
                    && y < r.y + r.height
                    && x >= 0.0
                    && y >= 0.0
                    && x < f64::from(self.width)
                    && y < f64::from(self.height)
                {
                    let mut cursor = doc
                        .hit((x + scroll.x) as f32, (y + scroll.y) as f32)
                        .map(|h| h.node_id);
                    while let Some(node) = cursor {
                        if node == id {
                            hit = true;
                            break;
                        }
                        cursor = doc.get_node(node).and_then(|n| n.parent);
                    }
                }
                let _ = writeln!(
                    output,
                    "{tag} {index} {} {} {} {} {} {}",
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    u8::from(hit),
                    u8::from(doc.get_focussed_node_id() == Some(id))
                );
            }
        }
        output
    }

    pub fn dump_dom(&self) -> String {
        self.doc.borrow().root_element().outer_html()
    }

    /// Current page title from the `<title>` in `<head>`, falling back to the host.
    ///
    /// The title that the document reports through the shell can come from an
    /// inline SVG `<title>` in the body, so it is not used.
    #[must_use]
    pub fn title(&self) -> String {
        extract_title(&self.doc.borrow(), &self.url)
    }

    pub fn has_pending_resources(&self) -> bool {
        self.resources.is_pending()
    }

    /// True while critical subresources (such as external stylesheets) are still
    /// being fetched.
    #[must_use]
    pub fn has_pending_critical_resources(&self) -> bool {
        self.doc.borrow().has_pending_critical_resources()
    }

    /// Drain completed network subresource messages and re-resolve style/layout.
    /// Returns `true` if the document updated and should be repainted.
    pub fn poll_and_resolve(&mut self) -> bool {
        if let Some(realm) = &mut self.realm
            && let Err(error) = realm.tick_timers()
        {
            eprintln!("Page timer: {error}");
        }
        let mut doc = self.doc.borrow_mut();
        doc.handle_messages();
        let polled = doc.poll(None);
        doc.resolve_and_settle(self.now(), None);
        let changed =
            polled || doc.has_changes() || self.shell_sink.dirty.swap(false, Ordering::Relaxed);
        if changed {
            doc.clear_changes();
        }
        changed
    }

    /// Resize the viewport and re-layout.
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) {
        let width = width.max(1);
        let height = height.max(1);
        let scale = if scale <= 0.0 { 1.0 } else { scale };
        if self.width == width && self.height == height && (self.scale - scale).abs() < 0.001 {
            return;
        }
        self.width = width;
        self.height = height;
        self.scale = scale;
        let viewport = Viewport::new(width, height, scale, ColorScheme::Light);
        self.doc.borrow_mut().set_viewport(viewport);
        self.frame.resize(width, height);
        let now = self.now();
        self.doc.borrow_mut().resolve_and_settle(now, None);
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    /// Paint the current viewport on CPU via `vello_cpu` and return the RGBA8 buffer.
    pub fn render_rgba(&mut self) -> &[u8] {
        let scale = self.scale as f64;
        let width = self.width;
        let height = self.height;
        let mut doc = self.doc.borrow_mut();
        self.frame.render(|scene| {
            blitz_paint::paint_scene(scene, &mut doc, scale, width, height, 0, 0);
        })
    }

    pub fn save_png(&mut self, path: &Path) -> std::io::Result<()> {
        self.render_rgba();
        self.frame.save_png(path)
    }

    pub fn screenshot(&mut self) -> std::io::Result<Vec<u8>> {
        self.render_rgba();
        let mut result = Vec::new();
        self.frame.write_png(&mut result)?;
        Ok(result)
    }

    pub fn evaluate(&mut self, source: &str) -> Result<ScriptValue, String> {
        let result = self
            .realm
            .as_mut()
            .ok_or("JavaScript is disabled")?
            .evaluate(source);
        self.poll_and_resolve();
        self.shell_sink.dirty.store(true, Ordering::Release);
        result
    }

    /// Scroll the document viewport by `(dx, dy)` in CSS pixels, clamped to the
    /// content size.
    pub fn scroll_by(&mut self, dx: f64, dy: f64) {
        // Blitz accepts input deltas, which have the opposite sign to scroll offsets.
        self.doc.borrow_mut().scroll_viewport_by(-dx, -dy);
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    /// Handle mouse wheel scroll at viewport coordinates `(x, y)`.
    pub fn handle_wheel(&mut self, x: f32, y: f32, dx: f64, dy: f64) {
        let now = self.now();
        let scroll = self.doc.borrow().viewport_scroll();
        let event = UiEvent::new(
            UiEventData::Wheel(BlitzWheelEvent {
                delta: BlitzWheelDelta::Pixels(dx, dy),
                phase: BlitzWheelPhase::Moved,
                source: BlitzWheelSource::Wheel,
                coords: PointerCoords {
                    page_x: x + scroll.x as f32,
                    page_y: y + scroll.y as f32,
                    screen_x: x,
                    screen_y: y,
                    client_x: x,
                    client_y: y,
                },
                buttons: MouseEventButtons::None,
                mods: Modifiers::empty(),
                element: Default::default(),
            }),
            now,
        );
        self.doc.borrow_mut().handle_ui_event(event);
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    fn make_pointer_event(&self, x: f32, y: f32, pressed: bool) -> BlitzPointerEvent {
        let scroll = self.doc.borrow().viewport_scroll();
        BlitzPointerEvent {
            id: BlitzPointerId::mouse(),
            is_primary: true,
            coords: PointerCoords {
                page_x: x + scroll.x as f32,
                page_y: y + scroll.y as f32,
                screen_x: x,
                screen_y: y,
                client_x: x,
                client_y: y,
            },
            button: MouseEventButton::Main,
            buttons: if pressed {
                MouseEventButtons::Primary
            } else {
                MouseEventButtons::None
            },
            mods: Modifiers::empty(),
            details: Default::default(),
            element: Default::default(),
            active_pointers: Default::default(),
        }
    }

    /// Handle pointer movement in logical viewport coordinates.
    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let now = self.now();
        let ev = self.make_pointer_event(x, y, false);
        self.doc
            .borrow_mut()
            .handle_ui_event(UiEvent::new(UiEventData::PointerMove(ev), now));
    }

    /// Handle primary mouse button press/release at logical viewport coordinates.
    pub fn handle_mouse_button(&mut self, x: f32, y: f32, pressed: bool) {
        let now = self.now();
        let ev = self.make_pointer_event(x, y, pressed);
        let data = if pressed {
            UiEventData::PointerDown(ev)
        } else {
            UiEventData::PointerUp(ev)
        };
        self.doc
            .borrow_mut()
            .handle_ui_event(UiEvent::new(data, now));
        if !pressed {
            let target = {
                let doc = self.doc.borrow();
                let scroll = doc.viewport_scroll();
                doc.hit(x + scroll.x as f32, y + scroll.y as f32)
                    .map(|hit| hit.node_id)
            };
            self.dispatch_script_event(target, "click");
        }
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    fn dispatch_script_event(
        &mut self,
        mut target: Option<blitz_dom::NodeId>,
        event: &'static str,
    ) {
        let Some(realm) = &mut self.realm else { return };
        for _ in 0..64 {
            let Some(id) = target else { break };
            target = self.doc.borrow().get_node(id).and_then(|node| node.parent);
            if let Err(error) = realm.dispatch(id.as_u64(), event) {
                eprintln!("Page event: {error}");
                break;
            }
        }
    }

    /// Forward a text/key event to the focused element in the document (e.g. `<input>`).
    pub fn handle_key_event(&mut self, mut event: BlitzKeyEvent, pressed: bool) {
        let now = self.now();
        event.state = if pressed {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        let data = if pressed {
            UiEventData::KeyDown(event)
        } else {
            UiEventData::KeyUp(event)
        };
        self.doc
            .borrow_mut()
            .handle_ui_event(UiEvent::new(data, now));
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    /// Deliver a logical key from a frontend to the focused page control.
    pub fn press_key(&mut self, value: &str, shift: bool, control: bool) {
        let Ok(key) = value.parse::<keyboard_types::Key>() else {
            return;
        };
        let text = match &key {
            keyboard_types::Key::Character(text) if !control => Some(text.as_str().into()),
            _ => None,
        };
        let mut modifiers = Modifiers::empty();
        modifiers.set(Modifiers::SHIFT, shift);
        modifiers.set(Modifiers::CONTROL, control);
        let event = BlitzKeyEvent {
            key,
            text,
            modifiers,
            code: keyboard_types::Code::Unidentified,
            location: keyboard_types::Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
        };
        self.handle_key_event(event.clone(), true);
        self.handle_key_event(event, false);
        let target = self.doc.borrow().get_focussed_node_id();
        self.dispatch_script_event(target, "input");
    }

    /// Return the resolved `href` of an `<a href>` ancestor under `(x, y)`, if any.
    #[must_use]
    pub fn hovered_link(&self, x: f32, y: f32) -> Option<String> {
        let scroll = self.doc.borrow().viewport_scroll();
        let doc = self.doc.borrow();
        let hit = doc.hit(x + scroll.x as f32, y + scroll.y as f32)?;
        let mut curr = Some(hit.node_id);
        while let Some(id) = curr {
            let node = doc.get_node(id)?;
            if let Some(el) = node.element_data()
                && el.name.local == blitz_dom::local_name!("a")
                && let Some(href) = el.attr(blitz_dom::local_name!("href"))
            {
                return self
                    .url
                    .join(href)
                    .map(|u| u.to_string())
                    .ok()
                    .or_else(|| Some(href.to_string()));
            }
            curr = node.parent;
        }
        None
    }

    /// Take the latest navigation request from this page.
    pub fn take_pending_navigation(&self) -> Option<PageNavigation> {
        self.nav_sink.pending.lock().ok()?.take()
    }
}

fn extract_title(doc: &BaseDocument, url: &Url) -> String {
    // Only a `<title>` that is a direct child of `<head>` names the page. The
    // first `<title>` in the tree can belong to an inline SVG in the body.
    if let Some(head) = doc.find_head_node() {
        for &child_id in &head.children {
            let Some(child) = doc.get_node(child_id) else {
                continue;
            };
            let is_title = child
                .element_data()
                .is_some_and(|el| el.name.local == blitz_dom::local_name!("title"));
            if !is_title {
                continue;
            }
            let mut text = String::new();
            for &text_id in &child.children {
                if let Some(t) = doc.get_node(text_id).and_then(|n| n.text_data()) {
                    text.push_str(&t.content);
                }
            }
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    url.host_str().unwrap_or(url.as_str()).to_string()
}

/// Publish a single capture. A failed write may discard only the directory
/// this call created, never an unread frame or another writer's work.
#[cfg(feature = "compat-fixtures")]
fn publish_fixture(
    dir: &std::path::Path,
    write: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let complete = dir.join("complete");
    if complete.try_exists()? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "capture not consumed",
        ));
    }
    let pending = dir.join("pending");
    std::fs::create_dir(&pending)?;
    let result = write(&pending).and_then(|()| std::fs::rename(&pending, complete));
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&pending);
    }
    result
}

#[cfg(all(test, feature = "compat-fixtures"))]
#[test]
fn failed_capture_allows_retry_and_preserves_unread_data() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("echeeweb-capture-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let pending = dir.join("pending");
    fs::create_dir(&pending).unwrap();
    assert!(publish_fixture(&dir, |_| Ok(())).is_err());
    fs::remove_dir(&pending).unwrap();
    assert!(
        publish_fixture(&dir, |p| {
            fs::write(p.join("partial"), "unfinished")?;
            Err(std::io::Error::other("simulated write failure"))
        })
        .is_err()
    );
    assert!(!pending.exists());
    publish_fixture(&dir, |p| fs::write(p.join("data"), "original")).unwrap();
    assert!(publish_fixture(&dir, |_| Ok(())).is_err());
    assert_eq!(
        fs::read_to_string(dir.join("complete/data")).unwrap(),
        "original"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use blitz_traits::net::DummyNetProvider;

    fn page(html: &str, width: u32, height: u32) -> WebPage {
        WebPage::from_html(
            Url::parse("https://example.com/").unwrap(),
            html,
            width,
            height,
            1.0,
            Arc::new(DummyNetProvider),
            build_font_context(),
            false,
        )
    }

    #[test]
    fn renders_styled_html_on_cpu() {
        let mut page = page(
            r#"<!doctype html><html><head><title>ECHeeweb Test</title>
               <style>body { background: #1e3a5f; color: #fff; padding: 24px; }
               h1 { color: #38bdf8; }</style></head>
               <body><h1>Hello ECHeeweb</h1></body></html>"#,
            640,
            400,
        );
        assert_eq!(page.title(), "ECHeeweb Test");
        let rgba = page.render_rgba();
        assert_eq!(rgba.len(), 640 * 400 * 4);
        let (pixels, _) = rgba.as_chunks::<4>();
        let has_navy = pixels
            .iter()
            .any(|px| px[0] == 0x1e && px[1] == 0x3a && px[2] == 0x5f && px[3] == 0xff);
        assert!(has_navy, "expected painted navy background pixels");
    }

    #[test]
    fn title_ignores_svg_title_in_body() {
        let page = page(
            r#"<html><head><title>Real Title</title></head>
               <body><svg><title>Icon</title></svg></body></html>"#,
            320,
            200,
        );
        assert_eq!(page.title(), "Real Title");
    }

    #[test]
    fn title_falls_back_to_host() {
        let page = page("<html><body>no title</body></html>", 320, 200);
        assert_eq!(page.title(), "example.com");
    }

    #[test]
    fn finds_link_under_pointer() {
        let page = page(
            r#"<html><body style="margin:0">
               <a href="/next" style="display:block;width:200px;height:50px">go</a>
               </body></html>"#,
            320,
            200,
        );
        assert_eq!(
            page.hovered_link(10.0, 10.0).as_deref(),
            Some("https://example.com/next")
        );
        assert_eq!(page.hovered_link(300.0, 150.0), None);
    }

    #[test]
    fn scroll_is_clamped_to_content() {
        let mut page = page(
            r#"<html style="height:200px"><body style="margin:0"><div style="height:1000px">tall</div></body></html>"#,
            320,
            200,
        );
        page.scroll_by(0.0, -500.0);
        assert!(page.doc.borrow().viewport_scroll().y.abs() < f64::EPSILON);
        page.scroll_by(0.0, 1.0e9);
        let y = page.doc.borrow().viewport_scroll().y;
        assert!((y - 800.0).abs() < 1.0, "expected about 800, got {y}");
    }
}
