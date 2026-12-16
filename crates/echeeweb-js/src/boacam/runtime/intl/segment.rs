//! ECMA-402 segmentation. Indices and boundaries use UTF-16 code units.
use super::*;
use icu_segmenter::{
    GraphemeClusterSegmenter, SentenceSegmenter, WordSegmenter,
    options::{SentenceBreakOptions, WordBreakOptions},
};

#[derive(Debug)]
pub(in super::super) struct Segmenter {
    locale: &'static str,
    granularity: String,
}

#[derive(Debug)]
pub(in super::super) struct Segments {
    text: Rc<[u16]>,
    // Each entry gives the exclusive end and, for word segmentation, its type.
    ends: Vec<(usize, Option<bool>)>,
}

fn incompatible() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid Segmenter receiver, options or constructor call",
    )
}

impl Runtime {
    fn segment_text(&mut self, state: &Segmenter, text: Rc<[u16]>) -> Js<V> {
        // Bound the total storage for retained boundaries even when callers
        // repeatedly segment the same source string.
        self.charge_text(text.len())?;
        let language = state
            .locale
            .parse::<icu_locale_core::LanguageIdentifier>()
            .map_err(|_| Fault::Internal)?;
        let mut ends = Vec::new();
        let mut push = |end, word| -> Js<()> {
            if end != 0 {
                self.tick()?;
                ends.push((end, word));
            }
            Ok(())
        };
        match state.granularity.as_str() {
            "word" => {
                let mut options = WordBreakOptions::default();
                options.content_locale = Some(&language);
                let segmenter =
                    WordSegmenter::try_new_auto(options).map_err(|_| Fault::Internal)?;
                for (end, kind) in segmenter
                    .as_borrowed()
                    .segment_utf16(&text)
                    .iter_with_word_type()
                {
                    push(end, Some(kind.is_word_like()))?;
                }
            }
            "sentence" => {
                let mut options = SentenceBreakOptions::default();
                options.content_locale = Some(&language);
                let segmenter = SentenceSegmenter::try_new(options).map_err(|_| Fault::Internal)?;
                for end in segmenter.as_borrowed().segment_utf16(&text) {
                    push(end, None)?;
                }
            }
            _ => {
                for end in GraphemeClusterSegmenter::new().segment_utf16(&text) {
                    push(end, None)?;
                }
            }
        }
        let proto = self.intrinsic("Segments.prototype")?;
        Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Segments(Rc::new(Segments { text, ends })),
        )))?))
    }

    fn segment_record(&mut self, data: &Segments, position: usize) -> Js<V> {
        let Some(&(end, word)) = data.ends.get(position) else {
            return Ok(V::Undefined);
        };
        let start = if position == 0 {
            0
        } else {
            data.ends[position - 1].0
        };
        self.charge_text(end - start)?;
        let obj = self.plain()?;
        self.property(
            obj,
            "segment".into(),
            V::String(Rc::from(&data.text[start..end])),
        )?;
        self.property(obj, "index".into(), V::Number(start as f64))?;
        self.property(obj, "input".into(), V::String(data.text.clone()))?;
        if let Some(flag) = word {
            self.property(obj, "isWordLike".into(), V::Bool(flag))?;
        }
        Ok(V::Object(obj))
    }

    pub(in super::super) fn segment_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.Segmenter" {
            let target = new.ok_or_else(incompatible)?;
            let proto = match self.get(target, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Intl.Segmenter.prototype")?,
            };
            self.temporary.push(proto);
            let tags = self.canonical_locales(arg(args, 0))?;
            let opt = match arg(args, 1) {
                V::Undefined => None,
                V::Object(key) => Some(key),
                _ => return Err(incompatible()),
            };
            self.intl_option(opt, "localeMatcher", &["lookup", "best fit"])?;
            let locale = tags.iter().find_map(|tag| lookup(tag)).unwrap_or("en-US");
            let granularity = self
                .intl_option(opt, "granularity", &["grapheme", "word", "sentence"])?
                .unwrap_or_else(|| "grapheme".into());
            let state = Segmenter {
                locale,
                granularity,
            };
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::Segmenter(Rc::new(state)),
            )))?));
        }
        let key = this.key()?;
        if id == "SegmentIterator.prototype.next" {
            let ObjectKind::SegmentIterator(data, index) = &mut self.object_mut(key)?.kind else {
                return Err(incompatible());
            };
            let data = data.clone();
            let position = *index;
            let done = position >= data.ends.len();
            if !done {
                *index += 1;
            }
            let value = self.segment_record(&data, position)?;
            let result = self.plain()?;
            self.property(result, "value".into(), value)?;
            self.property(result, "done".into(), V::Bool(done))?;
            return Ok(V::Object(result));
        }
        if id.starts_with("Segments.") {
            let ObjectKind::Segments(data) = &self.object(key)?.kind else {
                return Err(incompatible());
            };
            let data = data.clone();
            if id == "Segments.prototype.iterator" {
                let proto = self.intrinsic("SegmentIterator.prototype")?;
                return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                    Some(proto),
                    ObjectKind::SegmentIterator(data, 0),
                )))?));
            }
            let n = self.primitive(arg(args, 0), "number")?.number()?.trunc();
            if n < 0. || n >= data.text.len() as f64 {
                return Ok(V::Undefined);
            }
            // NaN converts to zero under ToIntegerOrInfinity.
            let position = data.ends.partition_point(|&(end, _)| end <= n as usize);
            return self.segment_record(&data, position);
        }
        let ObjectKind::Segmenter(state) = &self.object(key)?.kind else {
            return Err(incompatible());
        };
        let state = state.clone();
        if id == "Intl.Segmenter.prototype.resolvedOptions" {
            let obj = self.plain()?;
            self.property(obj, "locale".into(), V::text(state.locale))?;
            self.property(obj, "granularity".into(), V::text(&state.granularity))?;
            return Ok(V::Object(obj));
        }
        let V::String(text) = self.text_value(arg(args, 0))? else {
            return Err(Fault::Internal);
        };
        self.segment_text(&state, text)
    }
}
