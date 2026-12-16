//! Canonical Unicode BCP 47 locale identifiers for `Intl.getCanonicalLocales`.
//!
//! ICU4X supplies language, script, region, variant and subdivision aliases.
//! The tables here cover additional Unicode and transformed extension types.
use icu_locale::{Locale, LocaleCanonicalizer};

/// Keys whose boolean value may be written `yes`. The canonical value is `true`,
/// and then it is removed.
const YES_KEYS: [&str; 5] = ["kb", "kc", "kh", "kk", "kn"];

/// Canonicalizes `input`. Returns `None` if `input` is not a structurally valid
/// Unicode BCP 47 locale identifier, or if it repeats a subtag that must be unique.
pub(super) fn canonicalize(input: &str) -> Option<String> {
    let subtags = split(input)?;
    let tag = parse_tag(&subtags)?;
    let canonicalizer = LocaleCanonicalizer::new_extended();
    let mut parts = vec![canonical_base(&canonicalizer, &tag.base)?];
    let mut extensions = tag.extensions;
    // Extensions are in singleton order, and the private-use extension comes last.
    extensions.sort_by_key(|extension| (extension.singleton == 'x', extension.singleton));
    for extension in &extensions {
        parts.push(match extension.singleton {
            'u' => unicode_extension(&canonicalizer, &extension.subtags)?,
            't' => transform_extension(&canonicalizer, &extension.subtags)?,
            _ => raw_extension(extension),
        });
    }
    Some(parts.join("-"))
}

/// The language, script, region and variants of a tag, or of a `tlang`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Base {
    language: String,
    script: Option<String>,
    region: Option<String>,
    variants: Vec<String>,
}

/// An extension, with its singleton and its subtags, in lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Extension {
    singleton: char,
    subtags: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Tag {
    base: Base,
    extensions: Vec<Extension>,
}

/// Splits `input` into lowercase subtags. Each subtag has 1 to 8 ASCII
/// alphanumeric characters, so an empty subtag or a separator at either end is an error.
fn split(input: &str) -> Option<Vec<String>> {
    input
        .split('-')
        .map(|subtag| {
            let valid = (1..=8).contains(&subtag.len())
                && subtag.bytes().all(|byte| byte.is_ascii_alphanumeric());
            valid.then(|| subtag.to_ascii_lowercase())
        })
        .collect()
}

fn is_alpha(subtag: &str) -> bool {
    subtag.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn is_digit(subtag: &str) -> bool {
    subtag.bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) fn is_language(subtag: &str) -> bool {
    is_alpha(subtag) && matches!(subtag.len(), 2..=3 | 5..=8)
}

fn is_script(subtag: &str) -> bool {
    subtag.len() == 4 && is_alpha(subtag)
}

fn is_region(subtag: &str) -> bool {
    (subtag.len() == 2 && is_alpha(subtag)) || (subtag.len() == 3 && is_digit(subtag))
}

/// A variant has 5 to 8 characters, or 4 characters that start with a digit.
/// The subtags are already alphanumeric.
fn is_variant(subtag: &str) -> bool {
    match subtag.len() {
        5..=8 => true,
        4 => subtag.as_bytes()[0].is_ascii_digit(),
        _ => false,
    }
}

/// Takes the subtag at `*index` if it satisfies `matches`, and advances `*index`.
fn take(subtags: &[String], index: &mut usize, matches: fn(&str) -> bool) -> Option<String> {
    let subtag = subtags.get(*index)?;
    if !matches(subtag) {
        return None;
    }
    *index += 1;
    Some(subtag.clone())
}

/// Parses the language, script, region and variants from the start of `subtags`.
/// Returns them with the number of subtags used. Variants are sorted.
fn parse_base(subtags: &[String]) -> Option<(Base, usize)> {
    let language = subtags.first().filter(|s| is_language(s.as_str()))?.clone();
    let mut index = 1;
    let script = take(subtags, &mut index, is_script);
    let region = take(subtags, &mut index, is_region);
    let mut variants: Vec<String> = Vec::new();
    while let Some(variant) = subtags.get(index).filter(|s| is_variant(s.as_str())) {
        variants.push(variant.clone());
        index += 1;
    }
    variants.sort();
    if variants.windows(2).any(|p| p[0] == p[1]) {
        return None;
    }
    let base = Base {
        language,
        script,
        region,
        variants,
    };
    Some((base, index))
}

/// Parses a whole tag. Each singleton appears at most once. The private-use
/// extension `x` takes every subtag that follows it.
fn parse_tag(subtags: &[String]) -> Option<Tag> {
    let (base, mut index) = parse_base(subtags)?;
    let mut extensions: Vec<Extension> = Vec::new();
    while index < subtags.len() {
        if subtags[index].len() != 1 {
            return None;
        }
        let singleton = char::from(subtags[index].as_bytes()[0]);
        let start = index + 1;
        let end = if singleton == 'x' {
            subtags.len()
        } else {
            subtags[start..]
                .iter()
                .position(|subtag| subtag.len() == 1)
                .map_or(subtags.len(), |offset| start + offset)
        };
        let content = subtags[start..end].to_vec();
        if content.is_empty() || extensions.iter().any(|e| e.singleton == singleton) {
            return None;
        }
        extensions.push(Extension {
            singleton,
            subtags: content,
        });
        index = end;
    }
    Some(Tag { base, extensions })
}

fn raw_extension(extension: &Extension) -> String {
    let mut text = extension.singleton.to_string();
    for subtag in &extension.subtags {
        text.push('-');
        text.push_str(subtag);
    }
    text
}

/// Canonicalizes a language, script, region and variant sequence with ICU4X.
fn canonical_base(canonicalizer: &LocaleCanonicalizer, base: &Base) -> Option<String> {
    // ICU4X supports two and three letter languages. Preserve longer
    // well-formed language subtags when applying aliases to other fields.
    let long = base.language.len() > 3;
    let mut text = if long {
        "und".into()
    } else {
        base.language.clone()
    };
    for part in base
        .script
        .iter()
        .chain(base.region.iter())
        .chain(base.variants.iter())
    {
        text.push('-');
        text.push_str(part);
    }
    let mut locale = Locale::try_from_str(&text).ok()?;
    let _ = canonicalizer.canonicalize(&mut locale);
    let mut name = locale.to_string();
    if long {
        name.replace_range(..locale.id.language.as_str().len(), &base.language);
    }
    Some(name)
}

/// Keep extensions other than Unicode keywords intact across updates. ICU4X
/// cannot represent all transformed languages or repeated transformed keys.
pub(super) struct Record {
    pub locale: Locale,
    pub long: Option<String>,
    other: Vec<Extension>,
}
impl Record {
    pub fn parse(tag: &str) -> Option<Self> {
        let mut parsed = parse_tag(&split(tag)?)?;
        let long = (parsed.base.language.len() > 3).then_some(parsed.base.language);
        let base_end = tag
            .split('-')
            .take_while(|s| s.len() > 1)
            .map(|s| s.len() + 1)
            .sum::<usize>()
            - 1;
        let mut text = tag[..base_end].to_owned();
        if let Some(language) = &long {
            text.replace_range(..language.len(), "und");
        }
        if let Some(i) = parsed.extensions.iter().position(|e| e.singleton == 'u') {
            text.push('-');
            text.push_str(&raw_extension(&parsed.extensions.remove(i)));
        }
        Some(Self {
            locale: text.parse().ok()?,
            long,
            other: parsed.extensions,
        })
    }
    pub fn restore(&self, mut name: String) -> String {
        if let Some(language) = &self.long {
            name.replace_range(..self.locale.id.language.as_str().len(), language);
        }
        name
    }
    pub fn canonical(&self) -> Option<String> {
        let mut text = self.restore(self.locale.to_string());
        for ext in &self.other {
            text.push('-');
            text.push_str(&raw_extension(ext));
        }
        canonicalize(&text)
    }
}

/// Canonicalizes a `u` extension. Attributes come first, then keys in sorted order.
/// A key has a type that is removed when it is `true`, and a boolean `yes` in
/// the keys of `YES_KEYS` becomes `true` and is removed too.
fn unicode_extension(canonicalizer: &LocaleCanonicalizer, subtags: &[String]) -> Option<String> {
    let mut index = 0;
    let mut attributes: Vec<&str> = Vec::new();
    while let Some(attribute) = subtags.get(index).filter(|s| (3..=8).contains(&s.len())) {
        attributes.push(attribute.as_str());
        index += 1;
    }
    let mut keywords: Vec<(&str, Vec<&str>)> = Vec::new();
    while index < subtags.len() {
        let key = subtags[index].as_str();
        // A key has two characters, and its second character is a letter.
        if key.len() != 2 || !key.as_bytes()[1].is_ascii_alphabetic() {
            return None;
        }
        index += 1;
        let mut types = Vec::new();
        while let Some(value) = subtags.get(index).filter(|s| s.len() >= 3) {
            types.push(value.as_str());
            index += 1;
        }
        keywords.push((key, types));
    }
    attributes.sort_unstable();
    attributes.dedup();
    keywords.sort_by(|a, b| a.0.cmp(b.0));
    keywords.dedup_by_key(|pair| pair.0);
    let mut text = String::from("u");
    for attribute in attributes {
        text.push('-');
        text.push_str(attribute);
    }
    for (key, types) in keywords {
        let value = canonical_keyword(canonicalizer, key, &types.join("-"));
        text.push('-');
        text.push_str(key);
        if !value.is_empty() {
            text.push('-');
            text.push_str(&value);
        }
    }
    Some(text)
}

/// The canonical value of a `u` keyword. An empty result means the key has no value.
fn canonical_keyword(canonicalizer: &LocaleCanonicalizer, key: &str, value: &str) -> String {
    if value == "true" || (value == "yes" && YES_KEYS.contains(&key)) {
        return String::new();
    }
    if key == "rg" || key == "sd" {
        return subdivision_alias(canonicalizer, value);
    }
    match (key, value) {
        ("ca", "ethiopic-amete-alem") => "ethioaa",
        ("ca", "islamicc") => "islamic-civil",
        ("ks", "primary") => "level1",
        ("ks", "tertiary") => "level3",
        ("ms", "imperial") => "uksystem",
        ("tz", zone) => zone_alias(zone),
        _ => value,
    }
    .to_owned()
}

fn zone_alias(zone: &str) -> &str {
    match zone {
        "aqams" => "nzakl",
        "cnckg" | "cnhrb" | "prc" => "cnsha",
        "cnkhg" => "cnurc",
        "cuba" => "cuhav",
        "egypt" => "egcai",
        "eire" => "iedub",
        "est" => "papty",
        "gmt0" => "gmt",
        "hongkong" => "hkhkg",
        "hst" => "ushnl",
        "iceland" => "isrey",
        "iran" => "irthr",
        "israel" => "jeruslm",
        "jamaica" => "jmkin",
        "japan" => "jptyo",
        "libya" => "lytip",
        "mst" => "usphx",
        "navajo" | "usnavajo" => "usden",
        "poland" => "plwaw",
        "portugal" => "ptlis",
        "roc" => "twtpe",
        "rok" => "krsel",
        "turkey" => "trist",
        "uct" | "zulu" => "utc",
        _ => zone,
    }
}

/// Replaces a subdivision alias with ICU4X. If ICU4X has no alias, or the value
/// is not a valid subdivision, the value is returned unchanged.
fn subdivision_alias(canonicalizer: &LocaleCanonicalizer, value: &str) -> String {
    let text = format!("und-u-sd-{value}");
    let Ok(mut locale) = Locale::try_from_str(&text) else {
        return value.to_owned();
    };
    let _ = canonicalizer.canonicalize(&mut locale);
    locale
        .to_string()
        .strip_prefix("und-u-sd-")
        .map_or_else(|| value.to_owned(), str::to_owned)
}

/// Canonicalizes a `t` extension. A `tlang` comes first, then the `tfield`
/// keys in sorted order. Each key has at least one value.
fn transform_extension(canonicalizer: &LocaleCanonicalizer, subtags: &[String]) -> Option<String> {
    let mut index = 0;
    let mut text = String::from("t");
    if subtags.first().is_some_and(|s| is_language(s.as_str())) {
        let (base, used) = parse_base(subtags)?;
        index = used;
        text.push('-');
        text.push_str(&canonical_base(canonicalizer, &base)?.to_ascii_lowercase());
    }
    let mut fields: Vec<(&str, Vec<&str>)> = Vec::new();
    while index < subtags.len() {
        let key = subtags[index].as_str();
        // A tkey has two characters: a letter, then a digit.
        if key.len() != 2 || !is_alpha(&key[..1]) || !key.as_bytes()[1].is_ascii_digit() {
            return None;
        }
        index += 1;
        let mut values = Vec::new();
        while let Some(value) = subtags.get(index).filter(|s| s.len() >= 3) {
            values.push(value.as_str());
            index += 1;
        }
        if values.is_empty() {
            return None;
        }
        if let [value] = values.as_mut_slice() {
            *value = match (key, *value) {
                ("d0", "name") => "charname",
                ("m0", "names") => "prprname",
                _ => *value,
            };
        }
        fields.push((key, values));
    }
    fields.sort_unstable();
    for (key, values) in fields {
        text.push('-');
        text.push_str(key);
        for value in values {
            text.push('-');
            text.push_str(value);
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::canonicalize;

    fn canonical(input: &str) -> String {
        canonicalize(input).unwrap_or_else(|| panic!("{input:?} was rejected"))
    }

    fn rejected(input: &str) {
        assert_eq!(canonicalize(input), None, "{input:?} was accepted");
    }

    #[test]
    fn subtag_casing_is_normalized() {
        assert_eq!(canonical("DE-de"), "de-DE");
        assert_eq!(canonical("EN-latn-us"), "en-Latn-US");
        assert_eq!(canonical("zh-hans-cn"), "zh-Hans-CN");
        assert_eq!(canonical("es-419"), "es-419");
        assert_eq!(canonical("und"), "und");
    }

    #[test]
    fn canonical_tags_are_unchanged() {
        for tag in ["en", "de-DE", "en-US-u-ca-gregory", "und-Latn-419"] {
            assert_eq!(canonical(tag), tag);
        }
    }

    #[test]
    fn variants_are_sorted_and_must_be_unique() {
        assert_eq!(canonical("sl-rozaj-biske-1994"), "sl-1994-biske-rozaj");
        assert_eq!(canonical("en-ca-newfound"), "en-CA-newfound");
        rejected("und-variant-variant");
        rejected("sl-rozaj-biske-rozaj");
    }

    #[test]
    fn extensions_are_written_in_singleton_order() {
        assert_eq!(
            canonical("it-u-nu-latn-ca-gregory"),
            "it-u-ca-gregory-nu-latn"
        );
        assert_eq!(
            canonical("und-u-ca-gregory-a-bar"),
            "und-a-bar-u-ca-gregory"
        );
        assert_eq!(canonical("und-u-ca-t-ca-x-t-u"), "und-t-ca-u-ca-x-t-u");
    }

    #[test]
    fn private_use_keeps_its_subtags_and_comes_last() {
        for tag in [
            "en-x-u-foo",
            "en-a-bar-x-u-foo",
            "en-x-u-foo-a-bar",
            "en-a-bar-u-baz-x-u-foo",
        ] {
            assert_eq!(canonical(tag), tag);
        }
    }

    #[test]
    fn unicode_attributes_come_before_keys() {
        assert_eq!(canonical("und-u-foo-ca-gregory"), "und-u-foo-ca-gregory");
        assert_eq!(canonical("en-u-foo"), "en-u-foo");
        assert_eq!(canonical("en-u-0c"), "en-u-0c");
    }

    #[test]
    fn duplicate_subtags_follow_extension_rules() {
        assert_eq!(canonical("en-u-ca-gregory-ca-buddhist"), "en-u-ca-gregory");
        assert_eq!(canonical("en-u-kf-kf"), "en-u-kf");
        rejected("en-a-bar-a-baz");
        assert_eq!(canonical("en-t-m0-true-m0-false"), "en-t-m0-false-m0-true");
        rejected("en-t-en-latn-latn");
        assert_eq!(canonical("en-u-foo-foo"), "en-u-foo");
    }

    #[test]
    fn boolean_yes_and_true_values_are_removed() {
        assert_eq!(canonical("und-u-kn-yes"), "und-u-kn");
        assert_eq!(canonical("und-u-kn-true"), "und-u-kn");
        assert_eq!(canonical("und-u-kb-yes-kc-yes"), "und-u-kb-kc");
        assert_eq!(canonical("und-u-kf-true"), "und-u-kf");
        // Only the five boolean keys above map yes to true.
        assert_eq!(canonical("und-u-co-yes"), "und-u-co-yes");
    }

    #[test]
    fn transformed_extensions_are_canonical() {
        assert_eq!(canonical("DE-T-M0-DIN-K0-QWERTZ"), "de-t-k0-qwertz-m0-din");
        assert_eq!(canonical("en-t-m0-true"), "en-t-m0-true");
        assert_eq!(
            canonical("en-t-en-latn-ca-emodeng"),
            "en-t-en-latn-ca-emodeng"
        );
        assert_eq!(
            canonical("en-t-d0-ascii-i0-handwrit"),
            "en-t-d0-ascii-i0-handwrit"
        );
        assert_eq!(canonical("en-t-ca"), "en-t-ca");
    }

    #[test]
    fn invalid_transformed_extensions_are_rejected() {
        let invalid = [
            "en-t",
            "en-t-",
            "en-t-x",
            "en-t-0",
            "en-t-0x-",
            "en-t-d0",
            "en-t-d0-m0",
            "en-t-m0-m0",
            "en-t-d0-x-private",
            "en-t-root",
            "en-t-abcdefghi",
            "en-t-ar-aao",
            "en-t-en-latn-latn",
            "en-t-en-0",
            "en-t-en-00",
            "en-t-en-0x",
            "en-t-en-x0",
            "en-t-en-latn-xyz",
            "en-t-en-latn-gb-abc",
            "en-t-en-latn-gb-abcdefghi",
        ];
        for tag in invalid {
            rejected(tag);
        }
    }

    #[test]
    fn structural_errors_are_rejected() {
        let invalid = [
            "",
            "-",
            "--",
            "-en",
            "en-",
            "en--US",
            "en-us-en-us",
            "e-US",
            "x-foo",
            "toolongtag1",
            "en-US-latn",
            "en_US",
            "en-a",
            "en-u",
            "en-x",
            "en-x-",
            "en-u-c0",
            "en-u-00",
            "en-\u{e9}",
        ];
        for tag in invalid {
            rejected(tag);
        }
    }

    #[test]
    fn canonicalization_is_idempotent() {
        for tag in [
            "DE-de",
            "it-u-nu-latn-ca-gregory",
            "und-u-kn-yes",
            "DE-T-M0-DIN-K0-QWERTZ",
            "en-x-u-foo-a-bar",
            "sl-rozaj-biske-1994",
        ] {
            let once = canonical(tag);
            assert_eq!(canonical(&once), once, "{tag:?}");
        }
    }

    // The tests below depend on the alias data that ICU4X ships.

    #[test]
    fn language_and_subdivision_aliases_come_from_icu() {
        assert_eq!(canonical("en-t-iw"), "en-t-he");
        assert_eq!(canonical("und-u-rg-cn11"), "und-u-rg-cnbj");
    }
}
