//! Normalization and case mapping for strings held as UTF-16 code units, using
//! ICU4X. An isolated surrogate is not a Unicode scalar value, so it is kept as
//! it is. The operation runs on each valid run on either side of it. A lone
//! surrogate never joins a run, and it cannot be cased or composed with.
use icu_casemap::CaseMapper;
use icu_locale_core::LanguageIdentifier;
use icu_normalizer::{ComposingNormalizer, DecomposingNormalizer};
use std::fmt;

/// Applies `operation` to `input` and returns the UTF-16 result.
///
/// `operation` is one of `"NFC"`, `"NFD"`, `"NFKC"`, `"NFKD"`, `"upper"` or
/// `"lower"`. Normalization ignores `locale`. Case mapping uses it. `limit` is
/// the largest allowed length of the result, in UTF-16 units. Returns `None`
/// for an unknown operation, or when the result would be longer than `limit`.
pub(super) fn transform(
    input: &[u16],
    operation: &str,
    locale: &LanguageIdentifier,
    limit: usize,
) -> Option<Vec<u16>> {
    let operation = Operation::parse(operation)?;
    let mut output = Output {
        units: Vec::new(),
        limit,
    };
    let mut start = 0;
    let mut index = 0;
    while index < input.len() {
        let unit = input[index];
        if is_high(unit) && input.get(index + 1).copied().is_some_and(is_low) {
            index += 2;
        } else if is_surrogate(unit) {
            operation.apply_run(&input[start..index], locale, &mut output)?;
            output.push_unit(unit)?;
            index += 1;
            start = index;
        } else {
            index += 1;
        }
    }
    operation.apply_run(&input[start..], locale, &mut output)?;
    Some(output.units)
}

fn is_high(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

fn is_low(unit: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&unit)
}

fn is_surrogate(unit: u16) -> bool {
    (0xD800..=0xDFFF).contains(&unit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Nfc,
    Nfd,
    Nfkc,
    Nfkd,
    Upper,
    Lower,
}

impl Operation {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "NFC" => Some(Self::Nfc),
            "NFD" => Some(Self::Nfd),
            "NFKC" => Some(Self::Nfkc),
            "NFKD" => Some(Self::Nfkd),
            "upper" => Some(Self::Upper),
            "lower" => Some(Self::Lower),
            _ => None,
        }
    }

    /// Applies the operation to a run of valid UTF-16. The caller guarantees
    /// that the run holds no lone surrogate, so the conversion cannot fail.
    fn apply_run(
        self,
        units: &[u16],
        locale: &LanguageIdentifier,
        output: &mut Output,
    ) -> Option<()> {
        if units.is_empty() {
            return Some(());
        }
        let text = String::from_utf16(units).ok()?;
        self.apply(&text, locale, output)
    }

    fn apply(self, text: &str, locale: &LanguageIdentifier, output: &mut Output) -> Option<()> {
        match self {
            Self::Nfc => ComposingNormalizer::new_nfc()
                .normalize_to(text, output)
                .ok(),
            Self::Nfkc => ComposingNormalizer::new_nfkc()
                .normalize_to(text, output)
                .ok(),
            Self::Nfd => DecomposingNormalizer::new_nfd()
                .normalize_to(text, output)
                .ok(),
            Self::Nfkd => DecomposingNormalizer::new_nfkd()
                .normalize_to(text, output)
                .ok(),
            Self::Upper => output.push_str(&CaseMapper::new().uppercase_to_string(text, locale)),
            Self::Lower => output.push_str(&CaseMapper::new().lowercase_to_string(text, locale)),
        }
    }
}

/// The result under construction. The length never exceeds `limit`.
struct Output {
    units: Vec<u16>,
    limit: usize,
}

impl Output {
    fn push_unit(&mut self, unit: u16) -> Option<()> {
        if self.units.len() >= self.limit {
            return None;
        }
        self.units.push(unit);
        Some(())
    }

    /// Appends `text` only if the whole text fits. A failed call adds nothing.
    fn push_str(&mut self, text: &str) -> Option<()> {
        let added = text.encode_utf16().count();
        if added > self.limit - self.units.len() {
            return None;
        }
        self.units.extend(text.encode_utf16());
        Some(())
    }
}

/// Lets the normalizers write into the output, and stop when it is full.
impl fmt::Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_str(text).ok_or(fmt::Error)
    }
}

#[cfg(test)]
mod tests {
    use super::transform;
    use icu_locale_core::LanguageIdentifier;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Runs `op` on `input` with the language `tag`, with no limit.
    fn apply(op: &str, input: &str, tag: &str) -> String {
        let locale: LanguageIdentifier = tag.parse().unwrap();
        let out = transform(&units(input), op, &locale, usize::MAX).unwrap();
        String::from_utf16(&out).unwrap()
    }

    fn raw(op: &str, input: &[u16], limit: usize) -> Option<Vec<u16>> {
        transform(input, op, &LanguageIdentifier::UNKNOWN, limit)
    }

    #[test]
    fn composition_and_decomposition_follow_the_canonical_forms() {
        assert_eq!(apply("NFC", "e\u{301}", "und"), "\u{e9}");
        assert_eq!(apply("NFD", "\u{e9}", "und"), "e\u{301}");
        assert_eq!(apply("NFD", "\u{212b}", "und"), "A\u{30a}");
        assert_eq!(apply("NFC", "\u{212b}", "und"), "\u{c5}");
        assert_eq!(apply("NFC", "\u{e9}", "und"), "\u{e9}");
    }

    #[test]
    fn compatibility_forms_fold_only_under_nfkc_and_nfkd() {
        assert_eq!(apply("NFC", "\u{fb01}", "und"), "\u{fb01}");
        assert_eq!(apply("NFKC", "\u{fb01}", "und"), "fi");
        assert_eq!(apply("NFKD", "\u{2460}", "und"), "1");
        assert_eq!(apply("NFKD", "\u{fb03}", "und"), "ffi");
    }

    #[test]
    fn full_and_simple_case_mappings_apply() {
        assert_eq!(apply("upper", "stra\u{df}e", "und"), "STRASSE");
        assert_eq!(apply("lower", "\u{c0}\u{c9}", "und"), "\u{e0}\u{e9}");
        assert_eq!(apply("upper", "\u{1c6}", "und"), "\u{1c4}");
    }

    #[test]
    fn lower_applies_final_sigma_by_context() {
        // The sigma at the end of a word becomes final sigma (U+03C2).
        assert_eq!(
            apply("lower", "\u{391}\u{394}\u{39f}\u{3a3}", "und"),
            "\u{3b1}\u{3b4}\u{3bf}\u{3c2}"
        );
        // A sigma at the start of a word stays a normal sigma.
        assert_eq!(apply("lower", "\u{3a3}\u{391}", "und"), "\u{3c3}\u{3b1}");
    }

    #[test]
    fn locale_changes_dotted_and_dotless_i() {
        assert_eq!(apply("upper", "istanbul", "tr"), "\u{130}STANBUL");
        assert_eq!(apply("lower", "I", "tr"), "\u{131}");
        assert_eq!(apply("lower", "\u{130}", "tr"), "i");
        assert_eq!(apply("upper", "istanbul", "und"), "ISTANBUL");
        assert_eq!(apply("NFC", "\u{e9}", "tr"), "\u{e9}");
    }

    #[test]
    fn lone_surrogates_are_kept_exactly() {
        let input = [0x61, 0xD800, 0x62, 0xDC00];
        assert_eq!(
            raw("upper", &input, usize::MAX),
            Some(vec![0x41, 0xD800, 0x42, 0xDC00])
        );
        let reversed = [0xDC00, 0x61];
        assert_eq!(
            raw("lower", &reversed, usize::MAX),
            Some(vec![0xDC00, 0x61])
        );
        let high_pair = [0xD800, 0xD800, 0xDC00];
        assert_eq!(
            raw("NFC", &high_pair, usize::MAX),
            Some(vec![0xD800, 0xD800, 0xDC00])
        );
    }

    #[test]
    fn surrogate_pairs_stay_together_and_are_cased() {
        // U+10428 DESERET SMALL LETTER LONG I has the capital U+10400.
        assert_eq!(apply("upper", "\u{10428}", "und"), "\u{10400}");
        let emoji = units("\u{1f600}\u{301}");
        assert_eq!(raw("NFD", &emoji, usize::MAX), Some(emoji.clone()));
        assert_eq!(raw("NFC", &emoji, usize::MAX), Some(emoji));
    }

    #[test]
    fn each_valid_run_is_processed_separately() {
        // Upper case and final sigma both work on the runs around the surrogate.
        assert_eq!(
            raw("upper", &[0x61, 0x42, 0xD800, 0x63], usize::MAX),
            Some(vec![0x41, 0x42, 0xD800, 0x43])
        );
        // The sigma is at the end of its run, so the context of the run decides.
        let mut input: Vec<u16> = units("\u{391}\u{3a3}");
        input.push(0xD800);
        assert_eq!(
            raw("lower", &input, usize::MAX),
            Some(
                units("\u{3b1}\u{3c2}")
                    .into_iter()
                    .chain([0xD800])
                    .collect()
            )
        );
        // A lone surrogate stops composition, so e and the mark stay apart.
        assert_eq!(
            raw("NFC", &[0x65, 0xD800, 0x301], usize::MAX),
            Some(vec![0x65, 0xD800, 0x301])
        );
    }

    #[test]
    fn empty_input_is_valid_for_every_operation() {
        for op in ["NFC", "NFD", "NFKC", "NFKD", "upper", "lower"] {
            assert_eq!(raw(op, &[], 0), Some(vec![]), "{op}");
        }
    }

    #[test]
    fn unknown_operations_are_rejected() {
        for op in ["", "nfc", "NFC ", "Upper", "NFKD2", "title"] {
            assert_eq!(raw(op, &units("a"), usize::MAX), None, "{op:?}");
            assert_eq!(raw(op, &[], usize::MAX), None, "{op:?} on empty input");
        }
    }

    #[test]
    fn limit_counts_utf16_units_of_the_result() {
        // "ß" upper-cases to "SS", which is two units.
        assert_eq!(raw("upper", &units("\u{df}"), 1), None);
        assert_eq!(raw("upper", &units("\u{df}"), 2), Some(units("SS")));
        // The pair U+10428 is two units, and upper-casing keeps two units.
        assert_eq!(raw("upper", &units("\u{10428}"), 1), None);
        assert_eq!(
            raw("upper", &units("\u{10428}"), 2),
            Some(units("\u{10400}"))
        );
        // NFKD of U+FB03 is three units.
        assert_eq!(raw("NFKD", &units("\u{fb03}"), 2), None);
        assert_eq!(raw("NFKD", &units("\u{fb03}"), 3), Some(units("ffi")));
        // NFC shrinks e plus a combining mark to one unit.
        assert_eq!(raw("NFC", &units("e\u{301}"), 1), Some(units("\u{e9}")));
    }

    #[test]
    fn limit_applies_to_lone_surrogates_and_to_the_whole_output() {
        assert_eq!(raw("NFC", &[0xD800], 0), None);
        assert_eq!(raw("NFC", &[0xD800], 1), Some(vec![0xD800]));
        assert_eq!(raw("NFC", &[0xD800, 0x61], 1), None);
        assert_eq!(raw("NFC", &[0xD800, 0x61], 2), Some(vec![0xD800, 0x61]));
        // "a" gives one unit, the lone surrogate gives one unit, "ß" gives two.
        let input = [0x61, 0xD800, 0xDF];
        assert_eq!(raw("upper", &input, 3), None);
        assert_eq!(
            raw("upper", &input, 4),
            Some(vec![0x41, 0xD800, 0x53, 0x53])
        );
    }

    #[test]
    fn an_empty_result_is_allowed_at_zero_limit() {
        assert_eq!(raw("lower", &[], 0), Some(vec![]));
        assert_eq!(raw("lower", &units("a"), 0), None);
    }
}
