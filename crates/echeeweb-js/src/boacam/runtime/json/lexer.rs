//! Strict JSON tokenizer for UTF-16 input. Each call reads one token and does
//! not recurse. The caller skips JSON whitespace before each call. This module
//! does not skip whitespace, so whitespace at the start of a token is an error.
//! Lone surrogates are kept as code units, both raw and escaped.

/// One JSON token. A `String` holds the decoded code units, so the escape
/// `\uD800` becomes the single unit 0xD800.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Token {
    OpenArray,
    CloseArray,
    OpenObject,
    CloseObject,
    Colon,
    Comma,
    String(Vec<u16>),
    Number(f64),
    Bool(bool),
    Null,
    End,
}

/// Reads the token that starts at `*pos`. `End` is returned only when no units
/// remain, and `*pos` does not move then. On success, `*pos` moves past the
/// token. The delimiter that follows the token is not read. On error, `*pos`
/// is unchanged.
pub(super) fn next(input: &[u16], pos: &mut usize) -> Result<Token, ()> {
    let start = *pos;
    if start >= input.len() {
        return Ok(Token::End);
    }
    let (token, end) = scan(input, start)?;
    *pos = end;
    Ok(token)
}

/// Returns the ASCII character at `index`, or `None` if the unit is not ASCII
/// or the index is past the end.
fn ascii_at(input: &[u16], index: usize) -> Option<u8> {
    input.get(index).and_then(|&unit| u8::try_from(unit).ok())
}

fn scan(input: &[u16], start: usize) -> Result<(Token, usize), ()> {
    match ascii_at(input, start) {
        Some(b'[') => Ok((Token::OpenArray, start + 1)),
        Some(b']') => Ok((Token::CloseArray, start + 1)),
        Some(b'{') => Ok((Token::OpenObject, start + 1)),
        Some(b'}') => Ok((Token::CloseObject, start + 1)),
        Some(b':') => Ok((Token::Colon, start + 1)),
        Some(b',') => Ok((Token::Comma, start + 1)),
        Some(b'"') => {
            let (units, end) = string(input, start + 1)?;
            Ok((Token::String(units), end))
        }
        Some(b't') => Ok((Token::Bool(true), literal(input, start, b"true")?)),
        Some(b'f') => Ok((Token::Bool(false), literal(input, start, b"false")?)),
        Some(b'n') => Ok((Token::Null, literal(input, start, b"null")?)),
        Some(b'-' | b'0'..=b'9') => number(input, start),
        _ => Err(()),
    }
}

/// Reads a string body that starts at `index`, just after the opening quote.
/// Returns the decoded units and the index after the closing quote.
fn string(input: &[u16], mut index: usize) -> Result<(Vec<u16>, usize), ()> {
    let mut units = Vec::new();
    loop {
        let unit = *input.get(index).ok_or(())?;
        index += 1;
        match unit {
            0x22 => return Ok((units, index)),
            0x5C => {
                let (decoded, next) = escape(input, index)?;
                units.push(decoded);
                index = next;
            }
            // JSON forbids raw control characters in strings.
            0x00..=0x1F => return Err(()),
            // Any other unit is kept, including a lone surrogate.
            _ => units.push(unit),
        }
    }
}

/// Decodes the escape whose letter is at `index`, just after the backslash.
/// Returns the unit and the index after the escape.
fn escape(input: &[u16], index: usize) -> Result<(u16, usize), ()> {
    let decoded = match ascii_at(input, index) {
        Some(b'"') => b'"',
        Some(b'\\') => b'\\',
        Some(b'/') => b'/',
        Some(b'b') => 0x08,
        Some(b'f') => 0x0C,
        Some(b'n') => 0x0A,
        Some(b'r') => 0x0D,
        Some(b't') => 0x09,
        // A \u escape keeps its unit even if it is a lone surrogate. A
        // high and a low escape in a row form a pair, as two units.
        Some(b'u') => return Ok((hex4(input, index + 1)?, index + 5)),
        _ => return Err(()),
    };
    Ok((u16::from(decoded), index + 1))
}

/// Reads exactly four hexadecimal digits, in either case, at `index`.
fn hex4(input: &[u16], index: usize) -> Result<u16, ()> {
    let digits = index
        .checked_add(4)
        .and_then(|end| input.get(index..end))
        .ok_or(())?;
    let mut value: u16 = 0;
    for &unit in digits {
        let digit = u8::try_from(unit)
            .ok()
            .and_then(|c| char::from(c).to_digit(16))
            .ok_or(())?;
        value = (value << 4) | digit as u16;
    }
    Ok(value)
}

/// Reads one of the literals `true`, `false` or `null` at `start`.
/// Returns the index after the literal.
fn literal(input: &[u16], start: usize, word: &[u8]) -> Result<usize, ()> {
    let matches = word
        .iter()
        .enumerate()
        .all(|(offset, &c)| ascii_at(input, start + offset) == Some(c));
    if !matches {
        return Err(());
    }
    boundary(input, start + word.len())
}

/// Reads a number at `start`, and checks it against the JSON grammar:
/// `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`.
fn number(input: &[u16], start: usize) -> Result<(Token, usize), ()> {
    let mut end = start;
    if ascii_at(input, end) == Some(b'-') {
        end += 1;
    }
    match ascii_at(input, end) {
        // A leading zero ends the integer part. "01" is an error, found by `boundary`.
        Some(b'0') => end += 1,
        Some(b'1'..=b'9') => end = digits(input, end)?,
        _ => return Err(()),
    }
    if ascii_at(input, end) == Some(b'.') {
        end = digits(input, end + 1)?;
    }
    if matches!(ascii_at(input, end), Some(b'e' | b'E')) {
        end += 1;
        if matches!(ascii_at(input, end), Some(b'+' | b'-')) {
            end += 1;
        }
        end = digits(input, end)?;
    }
    let end = boundary(input, end)?;
    // Every unit of the lexeme is ASCII, so the cast to `u8` loses nothing.
    let text: String = input[start..end]
        .iter()
        .map(|&unit| char::from(unit as u8))
        .collect();
    // Rust's parser rounds to nearest and returns infinity on overflow, as
    // ECMAScript does. "-0" gives negative zero.
    let value = text.parse::<f64>().map_err(|_| ())?;
    Ok((Token::Number(value), end))
}

/// Reads one or more ASCII digits at `index`, and returns the index after them.
fn digits(input: &[u16], mut index: usize) -> Result<usize, ()> {
    if !matches!(ascii_at(input, index), Some(b'0'..=b'9')) {
        return Err(());
    }
    while matches!(ascii_at(input, index), Some(b'0'..=b'9')) {
        index += 1;
    }
    Ok(index)
}

/// A number or literal must end at the end of input, at whitespace, or at a
/// structural character. Any other unit is an error, so `1x`, `01` and `1_0`
/// are rejected here.
fn boundary(input: &[u16], end: usize) -> Result<usize, ()> {
    match input.get(end) {
        None => Ok(end),
        Some(&unit) => match u8::try_from(unit) {
            Ok(b' ' | b'\t' | b'\n' | b'\r' | b',' | b':' | b'[' | b']' | b'{' | b'}') => Ok(end),
            _ => Err(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Token, next};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Reads one token from the start of `text`. Returns the token and `pos`.
    fn one(text: &str) -> Result<(Token, usize), ()> {
        let input = units(text);
        let mut pos = 0;
        next(&input, &mut pos).map(|token| (token, pos))
    }

    /// Reads every token of `text`. The caller skips JSON whitespace before each call.
    fn tokens(text: &str) -> Result<Vec<Token>, ()> {
        let input = units(text);
        let mut pos = 0;
        let mut out = Vec::new();
        loop {
            while matches!(input.get(pos).copied(), Some(0x20 | 0x09 | 0x0A | 0x0D)) {
                pos += 1;
            }
            match next(&input, &mut pos)? {
                Token::End => return Ok(out),
                token => out.push(token),
            }
        }
    }

    fn string(units: &[u16]) -> Token {
        Token::String(units.to_vec())
    }

    #[test]
    fn structural_tokens_are_one_unit_each() {
        assert_eq!(one("["), Ok((Token::OpenArray, 1)));
        assert_eq!(one("]"), Ok((Token::CloseArray, 1)));
        assert_eq!(one("{"), Ok((Token::OpenObject, 1)));
        assert_eq!(one("}"), Ok((Token::CloseObject, 1)));
        assert_eq!(one(":"), Ok((Token::Colon, 1)));
        assert_eq!(one(","), Ok((Token::Comma, 1)));
        assert_eq!(
            tokens("[{:,}]"),
            Ok(vec![
                Token::OpenArray,
                Token::OpenObject,
                Token::Colon,
                Token::Comma,
                Token::CloseObject,
                Token::CloseArray,
            ])
        );
    }

    #[test]
    fn end_is_returned_only_at_the_end_of_input() {
        let empty: [u16; 0] = [];
        let mut pos = 0;
        assert_eq!(next(&empty, &mut pos), Ok(Token::End));
        assert_eq!(pos, 0);

        let input = units("[");
        let mut pos = 1;
        assert_eq!(next(&input, &mut pos), Ok(Token::End));
        assert_eq!(pos, 1);

        // A position past the end is also the end of input.
        let mut pos = 99;
        assert_eq!(next(&input, &mut pos), Ok(Token::End));
        assert_eq!(pos, 99);
    }

    #[test]
    fn whitespace_is_not_skipped_by_next() {
        assert_eq!(one(" 1"), Err(()));
        assert_eq!(one("\t["), Err(()));
        let input = units("[ ]");
        let mut pos = 1;
        assert_eq!(next(&input, &mut pos), Err(()));
        assert_eq!(pos, 1, "an error leaves the position unchanged");
        // The caller that skips whitespace first reads the next token.
        pos = 2;
        assert_eq!(next(&input, &mut pos), Ok(Token::CloseArray));
    }

    #[test]
    fn delimiters_after_a_token_are_left_unread() {
        assert_eq!(one("1,2"), Ok((Token::Number(1.0), 1)));
        assert_eq!(one("1]"), Ok((Token::Number(1.0), 1)));
        assert_eq!(one("true}"), Ok((Token::Bool(true), 4)));
        assert_eq!(one("null:"), Ok((Token::Null, 4)));
        assert_eq!(one("\"a\","), Ok((string(&units("a")), 3)));
    }

    #[test]
    fn literals_are_read_exactly() {
        assert_eq!(one("true"), Ok((Token::Bool(true), 4)));
        assert_eq!(one("false"), Ok((Token::Bool(false), 5)));
        assert_eq!(one("null"), Ok((Token::Null, 4)));
        for bad in [
            "tru", "fals", "nul", "True", "NULL", "truex", "null1", "nan", "f_alse",
        ] {
            assert_eq!(one(bad), Err(()), "{bad}");
        }
    }

    #[test]
    fn simple_strings_and_empty_string() {
        assert_eq!(one("\"abc\""), Ok((string(&units("abc")), 5)));
        assert_eq!(one("\"\""), Ok((string(&[]), 2)));
        assert_eq!(one("\" \""), Ok((string(&units(" ")), 3)));
        // Code points above U+007F are kept as their UTF-16 units.
        assert_eq!(
            one("\"\u{e9}\u{1f600}\""),
            Ok((string(&units("\u{e9}\u{1f600}")), 5))
        );
    }

    #[test]
    fn simple_escapes_decode() {
        let text = r#""\"\\\/\b\f\n\r\t""#;
        assert_eq!(
            one(text),
            Ok((
                string(&[0x22, 0x5C, 0x2F, 0x08, 0x0C, 0x0A, 0x0D, 0x09]),
                text.len()
            ))
        );
    }

    #[test]
    fn unicode_escapes_decode_in_either_hex_case() {
        let text = r#""\u0041\u00e9\u00E9\u0000\uFFFF""#;
        assert_eq!(
            one(text),
            Ok((string(&[0x41, 0xE9, 0xE9, 0x00, 0xFFFF]), text.len()))
        );
    }

    #[test]
    fn escaped_surrogate_pair_is_kept_as_two_units() {
        let text = r#""\uD83D\uDE00""#;
        assert_eq!(one(text), Ok((string(&[0xD83D, 0xDE00]), text.len())));
        // The same pair as raw units in the input.
        let input = [0x22, 0xD83D, 0xDE00, 0x22];
        let mut pos = 0;
        assert_eq!(next(&input, &mut pos), Ok(string(&[0xD83D, 0xDE00])));
        assert_eq!(pos, 4);
    }

    #[test]
    fn lone_surrogate_escapes_are_preserved() {
        assert_eq!(one(r#""\uD800""#), Ok((string(&[0xD800]), 8)));
        assert_eq!(one(r#""\uDC00x""#), Ok((string(&[0xDC00, 0x78]), 9)));
        assert_eq!(one(r#""\uD800\u0041""#), Ok((string(&[0xD800, 0x41]), 14)));
        assert_eq!(
            one(r#""\uDBFF\uDBFF\uDFFF""#),
            Ok((string(&[0xDBFF, 0xDBFF, 0xDFFF]), 20))
        );
    }

    #[test]
    fn raw_lone_surrogates_in_input_are_preserved() {
        let input = [0x22, 0xD800, 0x61, 0xDC00, 0x22];
        let mut pos = 0;
        assert_eq!(next(&input, &mut pos), Ok(string(&[0xD800, 0x61, 0xDC00])));
        assert_eq!(pos, 5);
        // A high unit followed by a high unit is two lone units.
        let input = [0x22, 0xD800, 0xD800, 0x22];
        let mut pos = 0;
        assert_eq!(next(&input, &mut pos), Ok(string(&[0xD800, 0xD800])));
    }

    #[test]
    fn raw_control_characters_are_rejected_in_strings() {
        for unit in 0x00u16..=0x1F {
            let input = [0x22, unit, 0x22];
            let mut pos = 0;
            assert_eq!(next(&input, &mut pos), Err(()), "unit {unit:#04x}");
            assert_eq!(pos, 0);
        }
        // 0x7F is not a control character in JSON, so it is allowed.
        assert_eq!(one("\"\u{7f}\""), Ok((string(&[0x7F]), 3)));
    }

    #[test]
    fn malformed_strings_are_rejected() {
        let bad = [
            "\"abc",       // unterminated
            "\"\\",        // escape at end of input
            r#""\x""#,     // unknown escape
            r#""\'""#,     // single quote is not an escape
            r#""\u12""#,   // short \u escape
            r#""\u12G4""#, // non-hex digit
            r#""\u 041""#, // space is not a hex digit
            r#""\u+041""#, // sign is not a hex digit
            r#""\u00""#,   // quote ends the escape early
            r#""\u0041"#,  // unterminated after escape
        ];
        for text in bad {
            assert_eq!(one(text), Err(()), "{text}");
        }
    }

    #[test]
    fn valid_numbers_match_the_correctly_rounded_value() {
        let cases = [
            "0",
            "1",
            "-12",
            "1.5",
            "0.1",
            "1e2",
            "1E+2",
            "1e-2",
            "-1.25e+10",
            "123456789012345678901234567890",
            "5e-324",
            "1.7976931348623157e308",
        ];
        for text in cases {
            let expected: f64 = text.parse().unwrap();
            let (token, pos) = one(text).unwrap();
            assert_eq!(token, Token::Number(expected), "{text}");
            assert_eq!(pos, text.len());
        }
    }

    #[test]
    fn negative_zero_keeps_its_sign() {
        for text in ["-0", "-0.0", "-0e5", "-0E-0"] {
            match one(text) {
                Ok((Token::Number(value), _)) => {
                    assert_eq!(value, 0.0, "{text}");
                    assert!(value.is_sign_negative(), "{text} lost its sign");
                }
                other => panic!("{text}: {other:?}"),
            }
        }
        match one("0") {
            Ok((Token::Number(value), _)) => assert!(value.is_sign_positive()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn overflow_becomes_infinity_and_underflow_becomes_zero() {
        assert_eq!(one("1e400"), Ok((Token::Number(f64::INFINITY), 5)));
        assert_eq!(one("-1e400"), Ok((Token::Number(f64::NEG_INFINITY), 6)));
        assert_eq!(one("0e400"), Ok((Token::Number(0.0), 5)));
        let tiny = one("1e-400").unwrap().0;
        assert_eq!(tiny, Token::Number(0.0));
        match one("-1e-400") {
            Ok((Token::Number(value), _)) => {
                assert_eq!(value, 0.0);
                assert!(value.is_sign_negative());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn invalid_numbers_are_rejected() {
        let bad = [
            "-",
            "--1",
            "+1",
            ".5",
            "-.5",
            "01",
            "-01",
            "00",
            "1.",
            "1.e5",
            "1e",
            "1e+",
            "1e-",
            "1E",
            "1x",
            "1_000",
            "0x1",
            "- 1",
            "1..2",
            "-a",
            "NaN",
            "Infinity",
            "-Infinity",
            "1\"",
            "1\u{e9}",
        ];
        for text in bad {
            assert_eq!(one(text), Err(()), "{text}");
        }
    }

    #[test]
    fn leading_zero_followed_by_digit_is_rejected_before_the_next_token() {
        let input = units("01");
        let mut pos = 0;
        assert_eq!(next(&input, &mut pos), Err(()));
        assert_eq!(pos, 0);
    }

    #[test]
    fn number_followed_by_whitespace_or_structure_is_accepted() {
        assert_eq!(one("1 "), Ok((Token::Number(1.0), 1)));
        assert_eq!(one("2\n"), Ok((Token::Number(2.0), 1)));
        assert_eq!(one("3\t"), Ok((Token::Number(3.0), 1)));
        assert_eq!(one("4]"), Ok((Token::Number(4.0), 1)));
        assert_eq!(one("5}"), Ok((Token::Number(5.0), 1)));
    }

    #[test]
    fn invalid_start_units_are_rejected() {
        for text in ["a", "'", "+", "\u{feff}", "\u{e9}", "\u{2028}"] {
            assert_eq!(one(text), Err(()), "{text:?}");
        }
        let input = [0x00E9u16];
        let mut pos = 0;
        assert_eq!(next(&input, &mut pos), Err(()));
    }

    #[test]
    fn full_document_tokenizes_in_order() {
        let text = r#"{"a": [1, -0, true, null], "b": "x\u0041"}"#;
        assert_eq!(
            tokens(text),
            Ok(vec![
                Token::OpenObject,
                string(&units("a")),
                Token::Colon,
                Token::OpenArray,
                Token::Number(1.0),
                Token::Comma,
                Token::Number(-0.0),
                Token::Comma,
                Token::Bool(true),
                Token::Comma,
                Token::Null,
                Token::CloseArray,
                Token::Comma,
                string(&units("b")),
                Token::Colon,
                string(&units("xA")),
                Token::CloseObject,
            ])
        );
    }

    #[test]
    fn whitespace_only_and_empty_inputs_have_no_tokens() {
        assert_eq!(tokens(""), Ok(vec![]));
        assert_eq!(tokens(" \t\r\n "), Ok(vec![]));
    }

    #[test]
    fn a_long_input_is_read_without_recursion() {
        let mut text = "[".repeat(200_000);
        text.push_str(&"]".repeat(200_000));
        let tokens = tokens(&text).unwrap();
        assert_eq!(tokens.len(), 400_000);
        assert_eq!(tokens[199_999], Token::OpenArray);
        assert_eq!(tokens[200_000], Token::CloseArray);

        let long = format!("\"{}\"", "a".repeat(1_000_000));
        match one(&long) {
            Ok((Token::String(units), _)) => assert_eq!(units.len(), 1_000_000),
            other => panic!("{other:?}"),
        }
    }
}
