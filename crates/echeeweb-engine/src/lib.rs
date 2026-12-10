//! ECHeeweb rendering engine: wraps Servo/Blitz components (`html5ever`,
//! `stylo`, `taffy`, `parley` with `harfrust` + `skrifa`, `blitz-paint`, and
//! `anyrender_vello_cpu`) behind a clean page abstraction.

pub mod fonts;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{Document, DocumentConfig};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent,
    BlitzWheelPhase, BlitzWheelSource, KeyState, MouseEventButton, MouseEventButtons,
    PointerCoords, UiEvent, UiEventData,
};
use blitz_traits::navigation::{NavigationOptions, NavigationProvider};
use blitz_traits::net::NetProvider;
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use blitz_traits::time::Timestamp;
use echeeweb_core::BrowserError;
use echeeweb_js::{JsEngine, create_engine};
use keyboard_types::Modifiers;
use parley::FontContext;
use url::Url;

/// Collects link clicks and form submissions initiated inside a [`WebPage`].
#[derive(Default)]
struct NavigationSink {
    pending: Mutex<Vec<NavigationOptions>>,
}

impl NavigationProvider for NavigationSink {
    fn navigate_to(&self, options: NavigationOptions) {
        if let Ok(mut guard) = self.pending.lock() {
            guard.push(options);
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
    doc: HtmlDocument,
    renderer: VelloCpuImageRenderer,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    scale: f32,
    created_at: Instant,
    nav_sink: Arc<NavigationSink>,
    shell_sink: Arc<ShellSink>,
    js_engine: Box<dyn JsEngine>,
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
        javascript_enabled: bool,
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

        let mut doc = HtmlDocument::from_html(html, config);
        doc.resolve_and_settle(Timestamp::ZERO, None);

        let initial_title = extract_title(&doc, &url);
        let js_engine = create_engine(javascript_enabled, url.as_str(), &initial_title);

        let renderer = VelloCpuImageRenderer::new(width, height);
        let pixels = vec![255u8; (width as usize) * (height as usize) * 4];

        let page = Self {
            url,
            doc,
            renderer,
            pixels,
            width,
            height,
            scale,
            created_at: Instant::now(),
            nav_sink,
            shell_sink,
            js_engine,
        };
        page.shell_sink.dirty.store(true, Ordering::Relaxed);
        page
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

    #[must_use]
    pub fn js_backend_name(&self) -> &'static str {
        self.js_engine.backend_name()
    }

    /// Evaluate a snippet of JavaScript in the page's active JS engine.
    pub fn eval_js(&mut self, script: &str) -> Result<String, echeeweb_js::JsError> {
        self.js_engine.eval(script)
    }

    /// Current page title from the `<title>` in `<head>`, falling back to the host.
    ///
    /// The title that the document reports through the shell can come from an
    /// inline SVG `<title>` in the body, so it is not used.
    #[must_use]
    pub fn title(&self) -> String {
        extract_title(&self.doc, &self.url)
    }

    /// True while critical subresources (such as external stylesheets) are still
    /// being fetched.
    #[must_use]
    pub fn has_pending_critical_resources(&self) -> bool {
        self.doc.has_pending_critical_resources()
    }

    /// Drain completed network subresource messages and re-resolve style/layout.
    /// Returns `true` if the document updated and should be repainted.
    pub fn poll_and_resolve(&mut self) -> bool {
        self.doc.handle_messages();
        let polled = self.doc.poll(None);
        let now = self.now();
        self.doc.resolve_and_settle(now, None);
        let changed = polled
            || self.doc.has_changes()
            || self.shell_sink.dirty.swap(false, Ordering::Relaxed);
        if changed {
            self.doc.clear_changes();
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
        self.doc.set_viewport(viewport);
        self.renderer.resize(width, height);
        let now = self.now();
        self.doc.resolve_and_settle(now, None);
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    /// Paint the current viewport on CPU via `vello_cpu` and return the RGBA8 buffer.
    pub fn render_rgba(&mut self) -> &[u8] {
        let scale = self.scale as f64;
        let width = self.width;
        let height = self.height;
        let doc = &mut *self.doc;
        self.renderer.reset();
        self.renderer.render_to_vec(
            |scene| {
                blitz_paint::paint_scene(scene, doc, scale, width, height, 0, 0);
            },
            &mut self.pixels,
        );
        &self.pixels
    }

    /// Save the current rendered viewport to a PNG file (useful for automated
    /// verification and headless snapshots).
    pub fn save_png(&mut self, path: &Path) -> Result<(), BrowserError> {
        let width = self.width;
        let height = self.height;
        let rgba = self.render_rgba().to_vec();
        let img = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| BrowserError::Network("invalid RGBA buffer size".to_string()))?;
        img.save(path)
            .map_err(|e| BrowserError::Network(format!("save PNG {}: {e}", path.display())))?;
        Ok(())
    }

    /// Scroll the document viewport by `(dx, dy)` in CSS pixels, clamped to the
    /// content size.
    pub fn scroll_by(&mut self, dx: f64, dy: f64) {
        let content = self.doc.root_element().final_layout().size;
        let scale = f64::from(self.scale);
        let max_x = (f64::from(content.width) - f64::from(self.width) / scale).max(0.0);
        let max_y = (f64::from(content.height) - f64::from(self.height) / scale).max(0.0);
        let mut scroll = self.doc.viewport_scroll();
        scroll.x = (scroll.x + dx).clamp(0.0, max_x);
        scroll.y = (scroll.y + dy).clamp(0.0, max_y);
        self.doc.set_viewport_scroll(scroll);
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    /// Handle mouse wheel scroll at viewport coordinates `(x, y)`.
    pub fn handle_wheel(&mut self, x: f32, y: f32, dx: f64, dy: f64) {
        let now = self.now();
        let scroll = self.doc.viewport_scroll();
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
        self.doc.handle_ui_event(event);
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    fn make_pointer_event(&self, x: f32, y: f32, pressed: bool) -> BlitzPointerEvent {
        let scroll = self.doc.viewport_scroll();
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
        self.doc.handle_ui_event(UiEvent::new(data, now));
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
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
        self.doc.handle_ui_event(UiEvent::new(data, now));
        self.shell_sink.dirty.store(true, Ordering::Relaxed);
    }

    /// Return the resolved `href` of an `<a href>` ancestor under `(x, y)`, if any.
    #[must_use]
    pub fn hovered_link(&self, x: f32, y: f32) -> Option<String> {
        let scroll = self.doc.viewport_scroll();
        let hit = self.doc.hit(x + scroll.x as f32, y + scroll.y as f32)?;
        let mut curr = Some(hit.node_id);
        while let Some(id) = curr {
            let node = self.doc.get_node(id)?;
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

    /// Drain any link clicks or form submissions queued by user interaction.
    pub fn take_pending_navigations(&self) -> Vec<NavigationOptions> {
        self.nav_sink
            .pending
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }
}

fn extract_title(doc: &HtmlDocument, url: &Url) -> String {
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
            fonts::build_font_context(),
            true,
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
            r#"<html><body style="margin:0"><div style="height:1000px">tall</div></body></html>"#,
            320,
            200,
        );
        page.scroll_by(0.0, -500.0);
        assert!(page.doc.viewport_scroll().y.abs() < f64::EPSILON);
        page.scroll_by(0.0, 1.0e9);
        let y = page.doc.viewport_scroll().y;
        assert!((y - 800.0).abs() < 1.0, "expected about 800, got {y}");
    }
}
