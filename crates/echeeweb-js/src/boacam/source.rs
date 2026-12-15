//! Source text for the Boacam parser: the original UTF-16 code units, and a
//! UTF-8 text that a parser can read, with positions that map back.
//!
//! The parser works on UTF-8 `&str` and reports byte offsets. The page works
//! on UTF-16 code units, as ECMAScript does. [`Source`] keeps both forms and
//! maps a byte offset of the text to a code unit offset and to a line and
//! column.
//!
//! Caveats:
//!
//! - An isolated surrogate in the original units is shown to the parser as
//!   one U+FFFD placeholder (one code unit, three UTF-8 bytes). The parser
//!   text therefore differs from the original units at that place. A string
//!   value that the parser reads from the text has U+FFFD where the page had
//!   the surrogate. Use [`Source::units`] for the exact value.
//! - A real U+FFFD in the input is not different from a placeholder in the
//!   parser text. Only the units tell them apart.
//! - No Unicode normalization is done. The text and the units keep the same
//!   code points in the same order.
//! - Line breaks are LF, CR, CRLF (one break), U+2028 and U+2029. A position
//!   between the CR and the LF of a CRLF pair stays on the line of the CR.
//! - The BOM (U+FEFF) is kept as a code unit and counts in the offsets and
//!   the columns.

use std::fmt;

/// The largest source size, in UTF-16 code units.
pub const MAX_CODE_UNITS: usize = 4 * 1024 * 1024;

/// A recoverable error from [`Source::from_utf8`] or [`Source::from_utf16`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// The bytes are not valid UTF-8. `valid_up_to` is the length of the
    /// valid prefix, in bytes.
    InvalidUtf8 { valid_up_to: usize },
    /// The source has more than [`MAX_CODE_UNITS`] code units.
    TooLong { units: usize },
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 { valid_up_to } => {
                write!(f, "source is not valid UTF-8 after {valid_up_to} bytes")
            }
            Self::TooLong { units } => write!(
                f,
                "source has {units} code units, the limit is {MAX_CODE_UNITS}"
            ),
        }
    }
}

impl std::error::Error for SourceError {}

/// A position in the original source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    /// The UTF-16 code unit offset.
    pub offset: u32,
    /// The line, counted from 1.
    pub line: u32,
    /// The column, counted from 0, in UTF-16 code units from the line start.
    pub column: u32,
}

/// Source text with its original UTF-16 units and its parser text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    units: Vec<u16>,
    text: String,
    /// One entry after each multibyte character:
    /// (byte offset, code unit offset). Sorted by byte offset.
    map: Vec<(u32, u32)>,
    /// The code unit offset of each line start. The first entry is 0.
    line_starts: Vec<u32>,
}

impl Source {
    /// Build a source from UTF-8 bytes.
    ///
    /// Returns an error if the bytes are not valid UTF-8, or if the source
    /// has more than [`MAX_CODE_UNITS`] UTF-16 code units.
    pub fn from_utf8(bytes: &[u8]) -> Result<Self, SourceError> {
        let text = std::str::from_utf8(bytes).map_err(|error| SourceError::InvalidUtf8 {
            valid_up_to: error.valid_up_to(),
        })?;
        let count = text.encode_utf16().count();
        if count > MAX_CODE_UNITS {
            return Err(SourceError::TooLong { units: count });
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        Ok(Self::assemble(units, text.to_owned()))
    }

    /// Build a source from UTF-16 code units. Isolated surrogates are kept in
    /// [`Source::units`], and show as U+FFFD in [`Source::text`].
    ///
    /// Returns an error if there are more than [`MAX_CODE_UNITS`] units.
    pub fn from_utf16(units: &[u16]) -> Result<Self, SourceError> {
        if units.len() > MAX_CODE_UNITS {
            return Err(SourceError::TooLong { units: units.len() });
        }
        // Each isolated surrogate becomes one U+FFFD, which is one unit, so
        // the parser text has the same unit count as the original.
        let mut text = String::with_capacity(units.len());
        for decoded in char::decode_utf16(units.iter().copied()) {
            text.push(decoded.unwrap_or('\u{FFFD}'));
        }
        Ok(Self::assemble(units.to_vec(), text))
    }

    /// Build the maps from the units and the parser text. Each character of
    /// the text is one or two units, and it matches the units one for one.
    fn assemble(units: Vec<u16>, text: String) -> Self {
        let mut map = Vec::new();
        let mut unit = 0_u32;
        for (byte, character) in text.char_indices() {
            unit += character.len_utf16() as u32;
            if !character.is_ascii() {
                map.push(((byte + character.len_utf8()) as u32, unit));
            }
        }
        debug_assert_eq!(unit as usize, units.len());
        let line_starts = line_starts(&units);
        Self {
            units,
            text,
            map,
            line_starts,
        }
    }

    /// The parser text. Each isolated surrogate of the original is one U+FFFD.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The original UTF-16 code units.
    pub fn units(&self) -> &[u16] {
        &self.units
    }

    /// The code unit offset of a byte offset in [`Source::text`].
    ///
    /// Returns `None` if the byte offset is past the end, or if it is not on a
    /// character boundary.
    pub fn offset(&self, byte: u32) -> Option<u32> {
        if !self.text.is_char_boundary(byte as usize) {
            return None;
        }
        let i = self.map.partition_point(|&(end, _)| end <= byte);
        let (end, units) = self.map[..i].last().copied().unwrap_or_default();
        Some(units + (byte - end))
    }

    /// The line and column of a byte offset in [`Source::text`].
    ///
    /// Returns `None` in the same cases as [`Source::offset`].
    pub fn location(&self, byte: u32) -> Option<Location> {
        self.unit_location(self.offset(byte)?)
    }

    pub(super) fn unit_location(&self, offset: u32) -> Option<Location> {
        if offset as usize > self.units.len() {
            return None;
        }
        // The first line start is 0, so at least one start is <= offset.
        let index = self
            .line_starts
            .partition_point(|&start| start <= offset)
            .checked_sub(1)?;
        let start = *self.line_starts.get(index)?;
        Some(Location {
            offset,
            line: index as u32 + 1,
            column: offset - start,
        })
    }
}

/// The unit offset of each line start. A break is LF, U+2028, U+2029, or a
/// CR that is not followed by LF. A CRLF pair is one break, after its LF.
fn line_starts(units: &[u16]) -> Vec<u32> {
    let mut starts = vec![0_u32];
    for (index, &unit) in units.iter().enumerate() {
        let breaks = match unit {
            0x000A | 0x2028 | 0x2029 => true,
            0x000D => units.get(index + 1) != Some(&0x000A),
            _ => false,
        };
        if breaks {
            starts.push(index as u32 + 1);
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(offset: u32, line: u32, column: u32) -> Option<Location> {
        Some(Location {
            offset,
            line,
            column,
        })
    }

    fn utf8(text: &str) -> Source {
        Source::from_utf8(text.as_bytes()).expect("valid source")
    }

    #[test]
    fn empty_source_maps_the_start_and_end() {
        let source = utf8("");
        assert_eq!(source.text(), "");
        assert!(source.units().is_empty());
        assert_eq!(source.offset(0), Some(0));
        assert_eq!(source.location(0), loc(0, 1, 0));
        assert_eq!(source.offset(1), None);
    }

    #[test]
    fn invalid_utf8_is_a_recoverable_error() {
        assert_eq!(
            Source::from_utf8(&[0xFF]),
            Err(SourceError::InvalidUtf8 { valid_up_to: 0 })
        );
        assert_eq!(
            Source::from_utf8(&[b'a', 0xC3]),
            Err(SourceError::InvalidUtf8 { valid_up_to: 1 })
        );
        // An encoded surrogate is not UTF-8.
        assert_eq!(
            Source::from_utf8(&[0xED, 0xA0, 0x80]),
            Err(SourceError::InvalidUtf8 { valid_up_to: 0 })
        );
        // An overlong encoding of NUL is not UTF-8.
        assert_eq!(
            Source::from_utf8(&[0xC0, 0x80]),
            Err(SourceError::InvalidUtf8 { valid_up_to: 0 })
        );
    }

    #[test]
    fn invalid_utf8_error_displays_the_prefix() {
        let error = Source::from_utf8(&[b'a', 0xFF]).unwrap_err();
        assert_eq!(error.to_string(), "source is not valid UTF-8 after 1 bytes");
    }

    #[test]
    fn utf16_limit_accepts_exactly_the_maximum() {
        let units = vec![0x61_u16; MAX_CODE_UNITS];
        let source = Source::from_utf16(&units).expect("at the limit");
        assert_eq!(source.units().len(), MAX_CODE_UNITS);
    }

    #[test]
    fn utf16_limit_rejects_one_more_unit() {
        let units = vec![0x61_u16; MAX_CODE_UNITS + 1];
        assert_eq!(
            Source::from_utf16(&units),
            Err(SourceError::TooLong {
                units: MAX_CODE_UNITS + 1
            })
        );
    }

    #[test]
    fn utf8_limit_accepts_exactly_the_maximum_ascii() {
        let bytes = vec![b'a'; MAX_CODE_UNITS];
        assert!(Source::from_utf8(&bytes).is_ok());
        let bytes = vec![b'a'; MAX_CODE_UNITS + 1];
        assert_eq!(
            Source::from_utf8(&bytes),
            Err(SourceError::TooLong {
                units: MAX_CODE_UNITS + 1
            })
        );
    }

    #[test]
    fn utf8_limit_counts_code_units_not_bytes() {
        // Each emoji is four bytes and two code units. 65536 of them make
        // exactly the limit, with 262144 bytes.
        let at_limit = "\u{1F600}".repeat(MAX_CODE_UNITS / 2);
        assert_eq!(at_limit.len(), 4 * MAX_CODE_UNITS / 2);
        let source = Source::from_utf8(at_limit.as_bytes()).expect("at the limit");
        assert_eq!(source.units().len(), MAX_CODE_UNITS);

        let over = "\u{1F600}".repeat(MAX_CODE_UNITS / 2 + 1);
        assert_eq!(
            Source::from_utf8(over.as_bytes()),
            Err(SourceError::TooLong {
                units: MAX_CODE_UNITS + 2
            })
        );
    }

    #[test]
    fn bom_is_kept_and_counted() {
        let source = Source::from_utf8("\u{FEFF}a".as_bytes()).expect("valid");
        assert_eq!(source.text(), "\u{FEFF}a");
        assert_eq!(source.units(), &[0xFEFF, 0x61]);
        assert_eq!(source.offset(3), Some(1));
        assert_eq!(source.location(3), loc(1, 1, 1));
    }

    #[test]
    fn crlf_is_one_line_break() {
        // a(0) CR(1) LF(2) b(3)
        let source = utf8("a\r\nb");
        assert_eq!(source.location(0), loc(0, 1, 0));
        assert_eq!(source.location(1), loc(1, 1, 1));
        // Between CR and LF: still on the line of the CR.
        assert_eq!(source.location(2), loc(2, 1, 2));
        assert_eq!(source.location(3), loc(3, 2, 0));
        assert_eq!(source.location(4), loc(4, 2, 1));
    }

    #[test]
    fn lone_cr_lf_ls_and_ps_each_start_a_line() {
        let source = utf8("a\u{2028}b");
        // a(0) LS(1..4) b(4)
        assert_eq!(source.location(1), loc(1, 1, 1));
        assert_eq!(source.location(4), loc(2, 2, 0));

        let source = utf8("a\u{2029}b");
        assert_eq!(source.location(4), loc(2, 2, 0));

        let source = utf8("a\rb\nc");
        assert_eq!(source.location(2), loc(2, 2, 0));
        assert_eq!(source.location(4), loc(4, 3, 0));
    }

    #[test]
    fn positions_in_a_mixed_source() {
        // BOM, a, CRLF, b, CR, c, LF, d, LS, e, PS, astral, f
        let source = utf8("\u{FEFF}a\r\nb\rc\nd\u{2028}e\u{2029}\u{1F600}f");
        assert_eq!(source.units().len(), 15);
        assert_eq!(source.location(0), loc(0, 1, 0));
        assert_eq!(source.location(3), loc(1, 1, 1));
        assert_eq!(source.location(4), loc(2, 1, 2));
        assert_eq!(source.location(5), loc(3, 1, 3));
        assert_eq!(source.location(6), loc(4, 2, 0));
        assert_eq!(source.location(7), loc(5, 2, 1));
        assert_eq!(source.location(8), loc(6, 3, 0));
        assert_eq!(source.location(9), loc(7, 3, 1));
        assert_eq!(source.location(10), loc(8, 4, 0));
        assert_eq!(source.location(11), loc(9, 4, 1));
        assert_eq!(source.location(14), loc(10, 5, 0));
        assert_eq!(source.location(15), loc(11, 5, 1));
        assert_eq!(source.location(18), loc(12, 6, 0));
        assert_eq!(source.location(22), loc(14, 6, 2));
        assert_eq!(source.location(23), loc(15, 6, 3));
    }

    #[test]
    fn astral_characters_count_two_units_in_the_column() {
        // The emoji is 4 bytes and 2 units. The column of "x" is 2.
        let source = utf8("\u{1F600}x");
        assert_eq!(source.offset(4), Some(2));
        assert_eq!(source.location(4), loc(2, 1, 2));
    }

    #[test]
    fn mid_byte_offsets_are_rejected() {
        // é(0..2) €(2..5) 😀(5..9)
        let source = utf8("é€\u{1F600}");
        assert_eq!(source.offset(0), Some(0));
        assert_eq!(source.offset(1), None);
        assert_eq!(source.offset(2), Some(1));
        assert_eq!(source.offset(3), None);
        assert_eq!(source.offset(4), None);
        assert_eq!(source.offset(5), Some(2));
        assert_eq!(source.offset(6), None);
        assert_eq!(source.offset(9), Some(4));
        assert_eq!(source.location(1), None);
        assert_eq!(source.location(6), None);
    }

    #[test]
    fn offsets_past_the_end_are_rejected() {
        let source = utf8("ab");
        assert_eq!(source.offset(2), Some(2));
        assert_eq!(source.offset(3), None);
        assert_eq!(source.location(3), None);
        assert_eq!(source.location(u32::MAX), None);
    }

    #[test]
    fn map_is_monotonic_over_every_boundary() {
        let source = utf8("\u{FEFF}a\r\nb\u{2028}\u{1F600}é");
        let mut previous: Option<u32> = None;
        for (byte, _) in source.text().char_indices() {
            let unit = source.offset(byte as u32).expect("boundary");
            if let Some(prev) = previous {
                assert!(unit > prev, "unit {unit} does not follow {prev}");
            }
            previous = Some(unit);
        }
        let end = source.text().len() as u32;
        assert_eq!(source.offset(end), Some(source.units().len() as u32));
    }

    #[test]
    fn utf8_and_utf16_roundtrip_to_the_same_source() {
        let text = "\u{FEFF}a\r\nb\rc\nd\u{2028}e\u{2029}\u{1F600}f";
        let from_text = utf8(text);
        let from_units = Source::from_utf16(from_text.units()).expect("valid units");
        assert_eq!(from_units.text(), text);
        assert_eq!(from_units, from_text);
        let again = Source::from_utf8(from_units.text().as_bytes()).expect("valid");
        assert_eq!(again.units(), from_text.units());
    }

    #[test]
    fn every_byte_offset_roundtrips_through_units() {
        let text = "x\u{1F600}é\r\n\u{FEFF}z";
        let source = utf8(text);
        for (byte, _) in text.char_indices() {
            let unit = source.offset(byte as u32).expect("boundary");
            assert_eq!(unit as usize, text[..byte].encode_utf16().count());
        }
    }

    #[test]
    fn surrogate_pair_becomes_one_astral_character() {
        let source = Source::from_utf16(&[0xD83D, 0xDE00]).expect("valid");
        assert_eq!(source.text(), "\u{1F600}");
        assert_eq!(source.units(), &[0xD83D, 0xDE00]);
        assert_eq!(source.offset(4), Some(2));
        assert_eq!(source.offset(1), None);
    }

    #[test]
    fn isolated_surrogate_is_one_placeholder_unit() {
        // A(0) FFFD(1..4) B(4)
        let source = Source::from_utf16(&[0x41, 0xD800, 0x42]).expect("valid");
        assert_eq!(source.text(), "A\u{FFFD}B");
        assert_eq!(source.units(), &[0x41, 0xD800, 0x42]);
        assert_eq!(source.offset(1), Some(1));
        assert_eq!(source.offset(2), None);
        assert_eq!(source.offset(4), Some(2));
        assert_eq!(source.offset(5), Some(3));
    }

    #[test]
    fn lone_low_surrogates_and_a_trailing_high_surrogate() {
        let source = Source::from_utf16(&[0xDC00, 0xD83D]).expect("valid");
        assert_eq!(source.text(), "\u{FFFD}\u{FFFD}");
        assert_eq!(source.offset(3), Some(1));
        assert_eq!(source.offset(6), Some(2));
    }

    #[test]
    fn high_surrogate_before_a_pair_stays_isolated() {
        // D800 is isolated. D83D DE00 is one emoji.
        let source = Source::from_utf16(&[0xD800, 0xD83D, 0xDE00]).expect("valid");
        assert_eq!(source.text(), "\u{FFFD}\u{1F600}");
        assert_eq!(source.offset(3), Some(1));
        assert_eq!(source.offset(7), Some(3));
    }

    #[test]
    fn surrogate_units_do_not_change_line_positions() {
        // a(1) D800(1) LF(1) b(1): the LF starts line 2.
        let source = Source::from_utf16(&[0x61, 0xD800, 0x0A, 0x62]).expect("valid");
        assert_eq!(source.text(), "a\u{FFFD}\nb");
        assert_eq!(source.location(5), loc(3, 2, 0));
        assert_eq!(source.location(6), loc(4, 2, 1));
    }

    #[test]
    fn utf16_units_are_kept_exactly() {
        let units = [0x0D, 0x0A, 0x2028, 0xFEFF, 0xDC00];
        let source = Source::from_utf16(&units).expect("valid");
        assert_eq!(source.units(), &units);
    }
}
