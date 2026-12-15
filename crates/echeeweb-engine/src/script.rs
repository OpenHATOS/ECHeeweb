//! Adapter from the script host to the document on the page thread.

use std::{cell::RefCell, rc::Rc};

use blitz_dom::BaseDocument;
use echeeweb_js::{DomHost, Realm};

use std::sync::Arc;
use url::Url;

use crate::NavigationSink;

#[cfg(feature = "compat-fixtures")]
type RealmFactory = fn(Rc<dyn DomHost>) -> Result<Realm, String>;

#[cfg(feature = "compat-fixtures")]
static FIXTURE_FACTORY: std::sync::OnceLock<RealmFactory> = std::sync::OnceLock::new();

/// Select the realm constructor once, before any fixture page threads start.
/// Each browser run uses a fresh process. This never enables JavaScript.
#[cfg(feature = "compat-fixtures")]
pub fn select_fixture_backend(name: &str) -> Result<(), &'static str> {
    let factory: RealmFactory = match name {
        "boa" => Realm::boa,
        "boacam" => return Err("Boacam cannot execute browser fixtures yet"),
        _ => return Err("Unknown JavaScript fixture backend"),
    };
    FIXTURE_FACTORY
        .set(factory)
        .map_err(|_| "Fixture backend already selected")
}

pub(crate) fn new_realm(host: Rc<dyn DomHost>) -> Result<Realm, String> {
    #[cfg(feature = "compat-fixtures")]
    if let Some(factory) = FIXTURE_FACTORY.get() {
        return factory(host);
    }
    Realm::new(host)
}

pub(crate) struct ScriptHost {
    pub(crate) document: Rc<RefCell<BaseDocument>>,
    pub(crate) url: Url,
    pub(crate) navigations: Arc<NavigationSink>,
}

impl DomHost for ScriptHost {
    fn location(&self) -> [String; 9] {
        let url = &self.url;
        let hostname = url.host_str().unwrap_or_default();
        let port = url.port().map(|port| port.to_string()).unwrap_or_default();
        let host = if port.is_empty() {
            hostname.to_owned()
        } else {
            format!("{hostname}:{port}")
        };
        [
            url.to_string(),
            url.origin().ascii_serialization(),
            format!("{}:", url.scheme()),
            host,
            hostname.to_owned(),
            port,
            url.path().to_owned(),
            url.query()
                .map(|query| format!("?{query}"))
                .unwrap_or_default(),
            url.fragment()
                .map(|fragment| format!("#{fragment}"))
                .unwrap_or_default(),
        ]
    }

    fn navigate(&self, target: &str, replace: bool) -> Result<(), &'static str> {
        let url = self
            .url
            .join(target)
            .map_err(|_| "Invalid navigation URL")?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("Unsupported navigation scheme");
        }
        self.navigations.queue(url, replace);
        Ok(())
    }

    fn element_by_id(&self, name: &str) -> Option<u64> {
        Some(self.document.borrow().get_element_by_id(name)?.as_u64())
    }

    fn set_attribute(&self, id: u64, name: &str, value: &str) {
        let id = blitz_dom::NodeId::from_u64(id);
        let mut doc = self.document.borrow_mut();
        let Some(element) = doc.get_node(id).and_then(|node| node.element_data()) else {
            return;
        };
        let name = if element.name.ns == blitz_dom::ns!(html) {
            blitz_dom::LocalName::from(name.to_ascii_lowercase())
        } else {
            blitz_dom::LocalName::from(name)
        };
        doc.mutate().set_attribute(
            id,
            blitz_dom::QualName::new(None, blitz_dom::ns!(), name),
            value,
        );
    }

    fn bounding_rect(&self, id: u64) -> Option<[f64; 4]> {
        let rect = self
            .document
            .borrow()
            .get_client_bounding_rect(blitz_dom::NodeId::from_u64(id))?;
        Some([rect.x, rect.y, rect.width, rect.height])
    }

    fn query_selector(&self, selector: &str) -> Option<u64> {
        Some(
            self.document
                .borrow()
                .query_selector(selector)
                .ok()??
                .as_u64(),
        )
    }

    fn text_content(&self, id: u64) -> Option<String> {
        let doc = self.document.borrow();
        let node = doc.get_node(blitz_dom::NodeId::from_u64(id))?;
        node.element_data()?;
        Some(node.text_content())
    }

    fn set_text_content(&self, id: u64, value: &str) {
        let id = blitz_dom::NodeId::from_u64(id);
        let mut doc = self.document.borrow_mut();
        if doc
            .get_node(id)
            .and_then(|node| node.element_data())
            .is_none()
        {
            return;
        }
        let mut mutator = doc.mutate();
        let text = mutator.create_text_node(value);
        mutator.replace_children(id, &[text]);
    }
}
