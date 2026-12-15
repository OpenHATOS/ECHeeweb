//! In-memory browser sessions for explicitly enabled automation endpoints.

use std::{collections::BTreeMap, time::Duration};

use parley::FontContext;
use tokio::runtime::Handle;
use url::Url;

use crate::{HistoryStack, ScriptValue, Session, WebPage, build_font_context, build_page, settle};

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Browser {
    session: Session,
    fonts: FontContext,
    contexts: BTreeMap<u32, Page>,
    next_context: u32,
}

struct Page {
    page: WebPage,
    history: HistoryStack,
    size: (u32, u32),
}

pub struct ContextInfo {
    pub id: u32,
    pub url: String,
}

impl Browser {
    pub fn new(runtime: Handle, javascript: bool) -> Result<Self, String> {
        let session = Session::new(runtime, true)
            .map_err(|error| error.to_string())?
            .with_javascript(javascript);
        Ok(Self {
            session,
            fonts: build_font_context(),
            contexts: BTreeMap::new(),
            next_context: 1,
        })
    }

    pub async fn create(&mut self) -> Result<u32, String> {
        if self.contexts.len() >= 8 {
            return Err("Context limit reached".into());
        }
        let id = self.next_context;
        self.next_context = id.checked_add(1).ok_or("Context ID limit reached")?;
        let size = (1280, 900);
        let page = self
            .load(Url::parse("echeeweb://newtab").expect("built-in URL"), size)
            .await?;
        self.contexts.insert(
            id,
            Page {
                page,
                history: HistoryStack::new(),
                size,
            },
        );
        Ok(id)
    }

    pub fn contexts(&self) -> impl Iterator<Item = ContextInfo> + '_ {
        self.contexts.iter().map(|(&id, page)| ContextInfo {
            id,
            url: page.page.url().to_string(),
        })
    }

    pub fn close(&mut self, id: u32) -> Result<(), String> {
        self.contexts
            .remove(&id)
            .map(|_| ())
            .ok_or_else(|| "No such context".into())
    }

    async fn load(&self, url: Url, (width, height): (u32, u32)) -> Result<WebPage, String> {
        let document = tokio::time::timeout(TIMEOUT, self.session.load(url))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        let mut page = build_page(
            &document,
            &self.session,
            self.fonts.clone(),
            width,
            height,
            1.0,
        )
        .await;
        settle(&mut page, TIMEOUT)
            .await
            .map_err(|error| error.to_string())?;
        Ok(page)
    }

    pub async fn navigate(&mut self, id: u32, url: &str) -> Result<String, String> {
        let target = Url::parse(url).map_err(|error| error.to_string())?;
        let page = self.load(target, self.record(id)?.size).await?;
        let url = page.url().clone();
        let record = self.record_mut(id)?;
        record.history.push(url.clone(), page.title());
        record.page = page;
        Ok(url.to_string())
    }

    pub async fn reload(&mut self, id: u32) -> Result<String, String> {
        let record = self.record(id)?;
        let page = self.load(record.page.url().clone(), record.size).await?;
        let url = page.url().clone();
        let record = self.record_mut(id)?;
        record.history.replace_current(url.clone(), page.title());
        record.page = page;
        Ok(url.to_string())
    }

    pub async fn back(&mut self, id: u32) -> Result<String, String> {
        let record = self.record(id)?;
        let mut history = record.history.clone();
        let target = history
            .go_back()
            .ok_or("No previous history entry")?
            .url
            .clone();
        let page = self.load(target, record.size).await?;
        let url = page.url().clone();
        history.replace_current(url.clone(), page.title());
        let record = self.record_mut(id)?;
        record.history = history;
        record.page = page;
        Ok(url.to_string())
    }

    pub fn resize(&mut self, id: u32, width: u32, height: u32) -> Result<(), String> {
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return Err("Invalid viewport size".into());
        }
        let record = self.record_mut(id)?;
        record.size = (width, height);
        record.page.resize(width, height, 1.0);
        Ok(())
    }

    pub fn screenshot(&mut self, id: u32) -> Result<Vec<u8>, String> {
        #[cfg(feature = "compat-fixtures")]
        let tabs = self.contexts.len();
        let page = &mut self.record_mut(id)?.page;
        page.poll_and_resolve();
        let png = page.screenshot().map_err(|error| error.to_string())?;
        #[cfg(feature = "compat-fixtures")]
        if let Some(dir) = std::env::var_os("ECHEEWEB_FIXTURE_CAPTURE")
            && let Err(error) = page.fixture_snapshot(std::path::Path::new(&dir), tabs, &png)
        {
            // A diagnostic write cannot turn a valid protocol response into an error.
            eprintln!("Fixture capture: {error}");
        }
        Ok(png)
    }

    pub fn snapshot(&self, id: u32) -> Result<String, String> {
        Ok(self.record(id)?.page.dump_dom())
    }

    pub async fn click(&mut self, id: u32, x: f32, y: f32) -> Result<(), String> {
        let page = &mut self.record_mut(id)?.page;
        page.poll_and_resolve();
        page.handle_pointer_move(x, y);
        page.handle_mouse_button(x, y, true);
        page.handle_mouse_button(x, y, false);
        self.follow_pending(id).await.map(|_| ())
    }

    async fn follow_pending(&mut self, id: u32) -> Result<bool, String> {
        if let Some(target) = self.record_mut(id)?.page.take_pending_navigation() {
            if target.replace {
                let page = self.load(target.url, self.record(id)?.size).await?;
                let record = self.record_mut(id)?;
                record
                    .history
                    .replace_current(page.url().clone(), page.title());
                record.page = page;
            } else {
                self.navigate(id, target.url.as_str()).await?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    #[cfg(feature = "compat-fixtures")]
    pub fn wheel(&mut self, id: u32, x: u32, y: u32, delta: i32) -> Result<(), String> {
        let record = self.record_mut(id)?;
        if x >= record.size.0 || y >= record.size.1 {
            return Err("outside viewport".into());
        }
        record
            .page
            .handle_wheel(x as f32, y as f32, 0.0, -f64::from(delta));
        Ok(())
    }

    #[cfg(feature = "compat-fixtures")]
    /// A key can submit a form. Follow its bounded navigation chain and
    /// tell the adapter to stop the batch if the document or focus changed.
    pub async fn fixture_key(&mut self, id: u32, key: &str) -> Result<bool, String> {
        let focus = self.record(id)?.page.doc.borrow().get_focussed_node_id();
        self.key(id, key)?;
        tokio::time::timeout(TIMEOUT, async {
            for step in 0..10 {
                if !self.follow_pending(id).await? {
                    return Ok(step != 0
                        || focus != self.record(id)?.page.doc.borrow().get_focussed_node_id());
                }
            }
            if self.record(id)?.page.take_pending_navigation().is_some() {
                return Err("Key navigation limit reached".into());
            }
            Ok(true)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub fn key(&mut self, id: u32, key: &str) -> Result<(), String> {
        self.record_mut(id)?.page.press_key(key, false, false);
        Ok(())
    }

    pub fn evaluate(&mut self, id: u32, source: &str) -> Result<ScriptValue, String> {
        self.record_mut(id)?.page.evaluate(source)
    }

    fn record(&self, id: u32) -> Result<&Page, String> {
        self.contexts
            .get(&id)
            .ok_or_else(|| "No such context".into())
    }

    fn record_mut(&mut self, id: u32) -> Result<&mut Page, String> {
        self.contexts
            .get_mut(&id)
            .ok_or_else(|| "No such context".into())
    }
}
