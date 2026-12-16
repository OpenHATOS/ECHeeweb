//! At a fixed position the input contains only one prefix of a given
//! UTF-16 length. Set operations can therefore use lengths as identities,
//! including 0 for an empty alternative. Lookbehind uses suffixes instead.
use super::*;
use std::collections::BTreeSet;

type Lengths = BTreeSet<usize>;

struct Cursor<'a> {
    input: &'a [u16],
    pos: usize,
    reverse: bool,
    mode: Mode,
}
impl Cursor<'_> {
    fn read(&self, consumed: usize) -> Option<(u32, usize)> {
        if !self.reverse {
            return point(self.input, self.pos + consumed, self.mode.unicode);
        }
        let end = self.pos.checked_sub(consumed)?;
        if self.mode.unicode
            && end >= 2
            && let Some(pair @ (_, 2)) = point(self.input, end - 2, true)
        {
            return Some(pair);
        }
        point(self.input, end.checked_sub(1)?, false)
    }

    fn literals(&self, rt: &mut Runtime, options: &ClassStringDisjunction<'_>) -> Js<Lengths> {
        let mut lengths = Lengths::new();
        if options.body.is_empty() {
            lengths.insert(0);
        }
        'option: for literal in &options.body {
            rt.tick()?;
            let mut used = 0;
            for i in 0..literal.body.len() {
                rt.tick()?;
                let index = if self.reverse {
                    literal.body.len() - 1 - i
                } else {
                    i
                };
                let Some((c, width)) = self.read(used) else {
                    continue 'option;
                };
                if self.mode.canonical(c) != self.mode.canonical(literal.body[index].value) {
                    continue 'option;
                }
                used += width;
            }
            lengths.insert(used);
        }
        Ok(lengths)
    }

    fn emoji(&self, rt: &mut Runtime, name: &str) -> Js<Lengths> {
        let mut lengths = Lengths::new();
        let mut used = 0;
        // Unicode Emoji 17 has sequences of up to ten code points.
        let mut text = String::with_capacity(4 * MAX_EMOJI_POINTS);
        for _ in 0..MAX_EMOJI_POINTS {
            let Some((c, width)) = self.read(used) else {
                break;
            };
            rt.tick()?;
            let Some(ch) = char::from_u32(c) else { break };
            if self.reverse {
                text.insert(0, ch)
            } else {
                text.push(ch)
            }
            used += width;
            if let Some(kind) = emoji_kind(&text)
                && (name == "RGI_Emoji" || name == kind)
            {
                lengths.insert(used);
            }
        }
        Ok(lengths)
    }

    fn class(&self, rt: &mut Runtime, group: &CharacterClass<'_>) -> Js<Lengths> {
        use CharacterClassContents as Item;
        use CharacterClassContentsKind::*;
        let mut result = Lengths::new();
        let current = self.read(0);
        for (i, item) in group.body.iter().enumerate() {
            rt.tick()?;
            let lengths = match item {
                Item::NestedCharacterClass(x) => self.class(rt, x)?,
                Item::ClassStringDisjunction(x) => self.literals(rt, x)?,
                Item::UnicodePropertyEscape(p) if p.strings => self.emoji(rt, &p.name)?,
                _ => {
                    let mut one = Lengths::new();
                    if let Some((c, width)) = current {
                        let yes = match item {
                            Item::Character(x) => {
                                self.mode.canonical(x.value) == self.mode.canonical(c)
                            }
                            Item::CharacterClassEscape(x) => self.mode.escape(&x.kind, c),
                            Item::CharacterClassRange(x) => self
                                .mode
                                .case_variants(c)
                                .any(|v| (x.min.value..=x.max.value).contains(&v)),
                            Item::UnicodePropertyEscape(p) => self.mode.property(p, c)?,
                            _ => return Err(Fault::Internal),
                        };
                        if yes {
                            one.insert(width);
                        }
                    }
                    one
                }
            };
            if i == 0 {
                result = lengths;
            } else {
                match group.kind {
                    Union => result.extend(lengths),
                    Intersection => result.retain(|n| lengths.contains(n)),
                    Subtraction => result.retain(|n| !lengths.contains(n)),
                }
            }
            if result.len() > rt.limits.operands {
                return Err(Fault::Limit("regular expression string set"));
            }
        }
        if group.negative {
            // The parser rejects complements of sets that may contain strings.
            if let Some((_, width)) = current
                && !result.contains(&width)
            {
                return Ok(Lengths::from([width]));
            }
            result.clear();
        }
        Ok(result)
    }
}

const MAX_EMOJI_POINTS: usize = 10;
fn emoji_kind(text: &str) -> Option<&'static str> {
    let first = text.chars().next()?;
    // The emoji catalog omits the isolated hair and skin-tone components.
    if text.len() == first.len_utf8() && matches!(first as u32,0x1f3fb..=0x1f3ff|0x1f9b0..=0x1f9b3)
    {
        return Some("Basic_Emoji");
    }
    // The lookup accepts unqualified aliases. Only exact, fully qualified
    // strings are members of the ECMAScript properties.
    if emojis::get(text)?.as_str() != text {
        return None;
    }
    Some(if text.contains('\u{200d}') {
        "RGI_Emoji_ZWJ_Sequence"
    } else if text.ends_with('\u{20e3}') {
        "Emoji_Keycap_Sequence"
    } else if text.ends_with('\u{e007f}') {
        "RGI_Emoji_Tag_Sequence"
    } else if matches!(first as u32, 0x1f1e6..=0x1f1ff) {
        "RGI_Emoji_Flag_Sequence"
    } else if text
        .chars()
        .nth(1)
        .is_some_and(|ch| matches!(ch as u32, 0x1f3fb..=0x1f3ff))
    {
        "RGI_Emoji_Modifier_Sequence"
    } else {
        "Basic_Emoji"
    })
}

impl<'a> Machine<'a> {
    pub(super) fn set_atom(
        &self,
        rt: &mut Runtime,
        state: &mut State<'a>,
        term: &Term<'_>,
        saved: &mut Vec<State<'a>>,
        weight: &mut usize,
    ) -> Js<bool> {
        let cursor = Cursor {
            input: self.input,
            pos: state.pos,
            reverse: state.reverse,
            mode: state.mode,
        };
        let mut lengths = match term {
            Term::CharacterClass(group) => cursor.class(rt, group)?,
            Term::UnicodePropertyEscape(p) => cursor.emoji(rt, &p.name)?,
            _ => return Err(Fault::Internal),
        };
        let Some(longest) = lengths.pop_last() else {
            return Ok(false);
        };
        let end = |n| {
            if cursor.reverse {
                cursor.pos - n
            } else {
                cursor.pos + n
            }
        };
        // Pop the next-longest match first on backtracking.
        for length in lengths {
            rt.tick()?;
            *weight += state.weight();
            if *weight + state.weight() > rt.limits.operands {
                return Err(Fault::Limit("regular expression stack"));
            }
            let mut other = state.clone();
            other.pos = end(length);
            saved.push(other);
        }
        state.pos = end(longest);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_17_sequence_inventory() {
        // Compare distinct fully qualified sequences with the seven pinned
        // Test262 property-of-strings fixtures, including standalone components.
        let mut all = std::collections::HashSet::new();
        for emoji in emojis::iter() {
            all.insert(emoji.as_str().to_owned());
            if let Some(tones) = emoji.skin_tones() {
                all.extend(tones.map(|e| e.as_str().to_owned()));
            }
        }
        for c in (0x1f3fb..=0x1f3ff).chain(0x1f9b0..=0x1f9b3) {
            all.insert(char::from_u32(c).unwrap().to_string());
        }
        let mut counts = HashMap::new();
        for text in &all {
            assert!(text.chars().count() <= MAX_EMOJI_POINTS, "{text:?}");
            *counts.entry(emoji_kind(text).unwrap()).or_insert(0) += 1;
        }
        assert_eq!(
            counts,
            HashMap::from([
                ("Basic_Emoji", 1400),
                ("Emoji_Keycap_Sequence", 12),
                ("RGI_Emoji_Flag_Sequence", 259),
                ("RGI_Emoji_Tag_Sequence", 3),
                ("RGI_Emoji_Modifier_Sequence", 665),
                ("RGI_Emoji_ZWJ_Sequence", 1614),
            ])
        );
        assert_eq!(all.len(), 3953);
    }
}
