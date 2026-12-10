//! Adapter from the Boa DOM host to the document on the page thread.

use std::{cell::RefCell, rc::Rc};

use blitz_html::HtmlDocument;
use echeeweb_js::DomHost;

pub(crate) struct ScriptHost(pub Rc<RefCell<HtmlDocument>>);

impl DomHost for ScriptHost {
    fn bounding_rect(&self, id: u64) -> Option<[f64; 4]> {
        let rect = self
            .0
            .borrow()
            .get_client_bounding_rect(blitz_dom::NodeId::from_u64(id))?;
        Some([rect.x, rect.y, rect.width, rect.height])
    }

    fn query_selector(&self, selector: &str) -> Option<u64> {
        Some(self.0.borrow().query_selector(selector).ok()??.as_u64())
    }

    fn text_content(&self, id: u64) -> Option<String> {
        let doc = self.0.borrow();
        let node = doc.get_node(blitz_dom::NodeId::from_u64(id))?;
        node.element_data()?;
        Some(node.text_content())
    }

    fn set_text_content(&self, id: u64, value: &str) {
        let id = blitz_dom::NodeId::from_u64(id);
        let mut doc = self.0.borrow_mut();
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
