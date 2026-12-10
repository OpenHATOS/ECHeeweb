use url::Url;

/// One entry in a tab's navigation history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: Url,
    pub title: String,
}

/// Back/forward navigation history stack for a browser tab.
#[derive(Debug, Clone, Default)]
pub struct HistoryStack {
    entries: Vec<HistoryEntry>,
    index: Option<usize>,
}

impl HistoryStack {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Push a new navigation target, truncating any forward entries.
    pub fn push(&mut self, url: Url, title: impl Into<String>) {
        let title = title.into();
        if let Some(idx) = self.index {
            self.entries.truncate(idx + 1);
        }
        self.entries.push(HistoryEntry { url, title });
        self.index = Some(self.entries.len() - 1);
    }

    /// Update the title of the current entry.
    pub fn replace_current(&mut self, url: Url, title: impl Into<String>) {
        if let Some(entry) = self.current_mut() {
            entry.url = url;
            entry.title = title.into();
        }
    }

    #[must_use]
    pub fn current(&self) -> Option<&HistoryEntry> {
        self.index.and_then(|i| self.entries.get(i))
    }

    fn current_mut(&mut self) -> Option<&mut HistoryEntry> {
        self.index.and_then(|i| self.entries.get_mut(i))
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.index.is_some_and(|i| i > 0)
    }

    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.entries.len())
    }

    pub fn go_back(&mut self) -> Option<&HistoryEntry> {
        if self.can_go_back() {
            if let Some(i) = &mut self.index {
                *i -= 1;
            }
            self.current()
        } else {
            None
        }
    }

    pub fn go_forward(&mut self) -> Option<&HistoryEntry> {
        if self.can_go_forward() {
            if let Some(i) = &mut self.index {
                *i += 1;
            }
            self.current()
        } else {
            None
        }
    }
}
