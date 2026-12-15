//! Oxc validates ECMAScript property spellings. ICU4X supplies the sets,
//! including the Script_Extensions values and general category groups.
use super::*;
use icu_properties::{
    CodePointMapData, CodePointSetData, PropertyParser, props::*, script::ScriptWithExtensions,
};
use oxc_regular_expression::ast::UnicodePropertyEscape;

fn binary(name: &str, c: u32) -> Js<bool> {
    macro_rules! lookup {
        ($($prop:ident),*) => {
            $(if name.as_bytes()==$prop::NAME || name.as_bytes()==$prop::SHORT_NAME{
                return Ok(CodePointSetData::new::<$prop>().contains32(c));
            })*
        }
    }
    match name {
        "ASCII" => return Ok(c <= 127),
        "Any" => return Ok(true),
        "Assigned" => {
            return Ok(
                CodePointMapData::<GeneralCategory>::new().get32(c) != GeneralCategory::Unassigned
            );
        }
        "space" => return Ok(CodePointSetData::new::<WhiteSpace>().contains32(c)),
        _ => {}
    }
    lookup!(
        AsciiHexDigit,
        Alphabetic,
        BidiControl,
        BidiMirrored,
        Cased,
        CaseIgnorable,
        ChangesWhenCasefolded,
        ChangesWhenCasemapped,
        ChangesWhenNfkcCasefolded,
        ChangesWhenLowercased,
        ChangesWhenTitlecased,
        ChangesWhenUppercased,
        Dash,
        Deprecated,
        DefaultIgnorableCodePoint,
        Diacritic,
        EmojiModifierBase,
        EmojiComponent,
        EmojiModifier,
        Emoji,
        EmojiPresentation,
        Extender,
        ExtendedPictographic,
        GraphemeBase,
        GraphemeExtend,
        HexDigit,
        IdContinue,
        Ideographic,
        IdStart,
        IdsBinaryOperator,
        IdsTrinaryOperator,
        JoinControl,
        LogicalOrderException,
        Lowercase,
        Math,
        NoncharacterCodePoint,
        PatternSyntax,
        PatternWhiteSpace,
        QuotationMark,
        Radical,
        RegionalIndicator,
        SoftDotted,
        SentenceTerminal,
        TerminalPunctuation,
        UnifiedIdeograph,
        Uppercase,
        VariationSelector,
        WhiteSpace,
        XidContinue,
        XidStart
    );
    Err(Fault::Unsupported("Unicode binary property"))
}

pub(super) fn contains(prop: &UnicodePropertyEscape<'_>, c: u32) -> Js<bool> {
    if prop.strings {
        return Err(Fault::Unsupported("Unicode string property"));
    }
    let Some(value) = prop.value.as_deref() else {
        return binary(&prop.name, c);
    };
    match prop.name.as_str() {
        "General_Category" | "gc" => {
            let group = PropertyParser::<GeneralCategoryGroup>::new()
                .get_strict(value)
                .ok_or(Fault::Unsupported("general category"))?;
            Ok(group.contains(CodePointMapData::<GeneralCategory>::new().get32(c)))
        }
        "Script" | "sc" | "Script_Extensions" | "scx" => {
            let script = PropertyParser::<Script>::new()
                .get_strict(value)
                .ok_or(Fault::Unsupported("script name"))?;
            if matches!(prop.name.as_str(), "sc" | "Script") {
                Ok(CodePointMapData::<Script>::new().get32(c) == script)
            } else {
                Ok(ScriptWithExtensions::new().has_script32(c, script))
            }
        }
        _ => Err(Fault::Unsupported("Unicode property")),
    }
}

// Simple folding preserves one code point. Ignore multi-character mappings.
pub(super) struct Closure(pub Vec<u32>);
impl icu_casemap::ClosureSink for Closure {
    fn add_char(&mut self, c: char) {
        self.0.push(c.into())
    }
    fn add_string(&mut self, _: &str) {}
}
