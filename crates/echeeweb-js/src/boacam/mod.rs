//! Boacam frontend and opt-in interpreter. The page still executes scripts with the Boa adapter.
//! No data borrowed from the parser arena escapes compilation.
pub mod bytecode;
mod emit;
pub mod runtime;
mod source;
mod verify;
pub use bytecode::Bytecode;
pub use source::{Location, MAX_CODE_UNITS, Source, SourceError};
pub use verify::FlowError;

use oxc_allocator::Allocator;
use oxc_ast::{AstKind, ast::Expression};
use oxc_index::Idx;
use oxc_parser::{ParseOptions, Parser, config::TokensParserConfig};
use oxc_semantic::SemanticBuilder;
use oxc_span::{GetSpan, SourceType, Span as ByteSpan};
use std::{ops::Range, thread};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Script,
    Module,
}

// Oxc recognizes the proposed buffer-boundary assertions. ES2026 still
// rejects \A, \Z and \z in Unicode mode. Skip escaped backslashes.
fn buffer_boundary_escape(raw: &[u16]) -> bool {
    let mut units = raw.iter().copied();
    while let Some(c) = units.next() {
        if c == 92 && matches!(units.next(), Some(65 | 90 | 122)) {
            return true;
        }
    }
    false
}

/// A half-open range of UTF-16 code units in the original input.
pub type Span = Range<u32>;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Syntax {
        at: Option<Location>,
        message: String,
    },
    Limit {
        at: Location,
        resource: &'static str,
    },
    Internal(&'static str),
    Verification(bytecode::VerificationError),
}

#[derive(Debug)]
pub struct Token {
    pub span: Span,
    pub kind: &'static str,
}

impl Token {
    /// Exact original spelling, including any unpaired UTF-16 surrogates.
    pub fn raw<'s>(&self, source: &'s Source) -> &'s [u16] {
        &source.units()[self.span.start as usize..self.span.end as usize]
    }
}

#[derive(Debug)]
pub struct Scope {
    pub parent: Option<usize>,
    pub strict: bool,
    pub function: bool,
}

#[derive(Debug)]
pub struct Binding {
    pub name: String,
    pub scope: usize,
    pub declaration: Span,
}

/// A source occurrence of a declaration. Multiple occurrences may
/// introduce the same binding, including repeated var declarations.
#[derive(Debug)]
pub struct Declaration {
    pub span: Span,
    /// Scope at the source site, which can differ from the symbol owner.
    pub scope: usize,
    pub binding: usize,
}

#[derive(Debug)]
pub struct Reference {
    pub name: String,
    pub scope: usize,
    pub span: Span,
    /// Index in `Program::bindings`. None denotes a host or unbound name.
    pub binding: Option<usize>,
    pub read: bool,
    pub write: bool,
}

/// Metadata independent of the parser arena and of any live JavaScript realm.
#[derive(Debug)]
pub struct Program {
    /// Sloppy web-compat call targets. Evaluation must throw ReferenceError
    /// after the call, before evaluation of the assignment RHS.
    pub legacy_call_targets: Vec<Span>,
    pub tokens: Vec<Token>,
    pub scopes: Vec<Scope>,
    pub bindings: Vec<Binding>,
    pub declarations: Vec<Declaration>,
    pub references: Vec<Reference>,
}

// A conservative pre-parse budget, separate from the language grammar.
// Track each enclosing expression independently. A comma in a call cannot
// refund the cost of the surrounding chain. Count raw punctuation even in
// literals, but never refund work for separators inside comments or quotes.
fn preflight(source: &Source, raw: bool) -> Result<(), Error> {
    let mut depth = 0usize;
    let mut work = [0usize; 193];
    let mut word = false;
    let mut quote = None;
    let mut escaped = false;
    let mut line_comment = false;
    let mut block_comment = false;
    let mut chars = source.text().char_indices().peekable();
    while let Some((byte, ch)) = chars.next() {
        if line_comment {
            line_comment = !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}');
            continue;
        }
        if block_comment {
            if ch == '*' && chars.next_if(|&(_, c)| c == '/').is_some() {
                block_comment = false;
            }
            continue;
        }
        if let Some(end) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == end || matches!(ch, '\n' | '\r') {
                quote = None;
            }
            continue;
        }
        if !raw && ch == '/' {
            line_comment = chars.next_if(|&(_, c)| c == '/').is_some();
            block_comment = !line_comment && chars.next_if(|&(_, c)| c == '*').is_some();
        }
        if !raw && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        }
        // Backslashes in a run of escaped letters are not expression
        // operators. Count the run as one word, but still visit every
        // character so no escape can hide nesting or an operator chain.
        let next_word = ch.is_alphanumeric() || matches!(ch, '_' | '$' | '\\');
        if !ch.is_whitespace() && !(word && next_word) {
            work[depth] += 1;
        }
        word = next_word;
        let limit = |resource| Error::Limit {
            at: source.location(byte as u32).expect("character boundary"),
            resource,
        };
        let budget = if raw { 4096 } else { 1024 };
        if work[..=depth].iter().sum::<usize>() > budget {
            return Err(limit("work"));
        }
        match ch {
            ';' | ',' => work[depth] = 0,
            '(' | '[' | '{' => {
                depth += 1;
                if depth >= work.len() {
                    return Err(limit("nesting"));
                }
                work[depth] = 0;
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                if ch == '}' && depth == 0 {
                    work[depth] = 0;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Parse one script or module and check static semantics. This cannot load
/// modules, call the browser host, or execute a script.
pub fn parse(source: &Source, goal: Goal) -> Result<Program, Error> {
    frontend(source, goal, |program, _, _| Ok(program))
}

/// Emit and verify a heap-independent program. No code runs here.
pub fn compile(source: &Source, goal: Goal) -> Result<Bytecode, Error> {
    frontend(source, goal, |program, nodes, span| {
        emit::emit(source, goal, program, nodes, span)
    })
}

fn frontend<T: Send>(
    source: &Source,
    goal: Goal,
    finish: impl FnOnce(
        Program,
        &oxc_semantic::AstNodes<'_>,
        &dyn Fn(ByteSpan) -> Result<Span, Error>,
    ) -> Result<T, Error>
    + Send,
) -> Result<T, Error> {
    // Regexps and templates can contain apparent quotes or comments.
    // Also scan raw input so that these cannot mask a deep suffix.
    preflight(source, true)?;
    preflight(source, false)?;
    // Match the browser page stack even when called from a small test thread.
    thread::scope(|scope| {
        thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, || analyze(source, goal, finish))
            .map_err(|_| Error::Internal("cannot start parser thread"))?
            .join()
            .map_err(|_| Error::Internal("parser thread failed"))?
    })
}

// Preserve backslash parity for literal and dynamically constructed patterns.
fn pattern_text(units: &[u16], unicode: bool) -> Result<String, String> {
    use std::fmt::Write;
    let mut pattern = String::new();
    let mut escaped = false;
    for ch in char::decode_utf16(units.iter().copied()) {
        match ch {
            Ok(c) => {
                pattern.push(c);
                escaped = c == '\\' && !escaped;
            }
            Err(e) => {
                if escaped {
                    if unicode {
                        return Err("Invalid Unicode identity escape".into());
                    }
                    pattern.pop();
                }
                // Braces prevent a neighbouring four-digit escape from
                // pairing with a lone surrogate in Unicode mode.
                let unit = e.unpaired_surrogate();
                if unicode {
                    write!(pattern, "\\u{{{unit:04X}}}")
                } else {
                    write!(pattern, "\\u{unit:04X}")
                }
                .expect("write to string");
                escaped = false;
            }
        }
    }
    Ok(pattern)
}

// Oxc accepts UTF-8 only. Re-parse the literal with isolated surrogates
// represented by JS escapes. Never substitute a real U+FFFD or change the
// offsets of subsequent tokens. The caller retains the original token span.
fn check_pattern(units: &[u16]) -> Result<(), String> {
    let unicode = units
        .iter()
        .rev()
        .take_while(|&&c| c != u16::from(b'/'))
        .any(|&c| c == u16::from(b'u') || c == u16::from(b'v'));
    let pattern = pattern_text(units, unicode)?;
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, &pattern, SourceType::script())
        .with_options(ParseOptions {
            parse_regular_expression: true,
            ..ParseOptions::default()
        })
        .parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(error.to_string());
    }
    if parsed.fatal_error {
        return Err("invalid regular expression".into());
    }
    Ok(())
}

fn analyze<T>(
    source: &Source,
    goal: Goal,
    finish: impl FnOnce(
        Program,
        &oxc_semantic::AstNodes<'_>,
        &dyn Fn(ByteSpan) -> Result<Span, Error>,
    ) -> Result<T, Error>,
) -> Result<T, Error> {
    const MEMBER: &str = ".x ";
    const WIDTH: u32 = MEMBER.len() as u32;
    let projected = source.text().contains('\u{fffd}')
        && char::decode_utf16(source.units().iter().copied()).any(|c| c.is_err());
    let mut text = std::borrow::Cow::Borrowed(source.text());
    // Oxc rejects Annex B call targets before it builds the AST. Insert
    // a temporary member only at a reported target end. Validate every
    // repair against the AST and strictness of the enclosing scope below.
    let mut insertions = Vec::<u32>::new();
    loop {
        let allocator = Allocator::default();
        let source_type = match goal {
            Goal::Script => SourceType::script(),
            Goal::Module => SourceType::mjs(),
        };
        let parsed = Parser::new(&allocator, &text, source_type)
            .with_config(TokensParserConfig)
            .with_options(ParseOptions {
                parse_regular_expression: !projected,
                ..ParseOptions::default()
            })
            .parse();
        let original = |byte: u32| {
            let mut mapped = byte;
            for &start in &insertions {
                mapped -= byte.saturating_sub(start).min(WIDTH);
            }
            mapped
        };
        let diagnostic = |message: String, label: Option<u32>| Error::Syntax {
            at: label.and_then(|byte| source.location(original(byte))),
            message,
        };
        if let Some(error) = parsed.diagnostics.first() {
            if goal == Goal::Script
                && error.to_string() == "Cannot assign to this expression"
                && let Some(label) = error.labels.first()
            {
                let end = label.offset() + label.len();
                if text[..end as usize].ends_with(')') {
                    if insertions.len() >= 16 {
                        return Err(Error::Limit {
                            at: source.location(original(end)).unwrap(),
                            resource: "legacy targets",
                        });
                    }
                    drop(parsed);
                    text.to_mut().insert_str(end as usize, MEMBER);
                    for pos in &mut insertions {
                        if *pos >= end {
                            *pos += WIDTH;
                        }
                    }
                    insertions.push(end);
                    continue;
                }
            }
            return Err(diagnostic(
                error.to_string(),
                error.labels.first().map(|l| l.offset()),
            ));
        }
        if parsed.fatal_error {
            return Err(Error::Internal("parser returned no program"));
        }
        let checked = SemanticBuilder::new_compiler()
            .with_build_nodes(true)
            .build(&parsed.program);
        if let Some(error) = checked.diagnostics.first() {
            return Err(diagnostic(
                error.to_string(),
                error.labels.first().map(|l| l.offset()),
            ));
        }
        let offset = |byte| {
            source
                .offset(original(byte))
                .ok_or(Error::Internal("invalid parser offset"))
        };
        let span = |s: ByteSpan| -> Result<Span, Error> { Ok(offset(s.start)?..offset(s.end)?) };
        let mut tokens = Vec::with_capacity(parsed.tokens.len());
        for token in &parsed.tokens {
            if !token.kind().is_eof()
                && !insertions
                    .iter()
                    .any(|&p| (p..p + WIDTH).contains(&token.span().start))
            {
                if token.kind() == oxc_parser::Kind::RegExp {
                    let range = span(token.span())?;
                    let raw = &source.units()[range.start as usize..range.end as usize];
                    if let Some(end) = raw.iter().rposition(|&c| c == 47)
                        && raw[end + 1..].iter().any(|c| matches!(c, 117 | 118))
                        && buffer_boundary_escape(&raw[..end])
                    {
                        return Err(Error::Syntax {
                            at: source.unit_location(range.start),
                            message: "Invalid Unicode regular expression escape".into(),
                        });
                    }
                    if projected {
                        check_pattern(raw)
                            .map_err(|message| diagnostic(message, Some(token.span().start)))?;
                    }
                }
                tokens.push(Token {
                    span: span(token.span())?,
                    kind: token.kind().to_str(),
                });
            }
        }
        let semantic = checked.semantic;
        let table = semantic.scoping();
        let mut legacy_call_targets = Vec::new();
        for &pos in &insertions {
            let valid = semantic.nodes().iter().find_map(|node| {
                let AstKind::StaticMemberExpression(member) = node.kind() else {
                    return None;
                };
                if member.property.span.start != pos + 1
                    || table.scope_flags(node.scope_id()).is_strict_mode()
                {
                    return None;
                }
                let Expression::CallExpression(call) = &member.object else {
                    return None;
                };
                if call.optional || call.span.end != pos {
                    return None;
                }
                let target = match semantic.nodes().parent_kind(node.id()) {
                    AstKind::AssignmentExpression(expr) if !expr.operator.is_logical() => {
                        expr.left.span()
                    }
                    AstKind::UpdateExpression(expr) => expr.argument.span(),
                    AstKind::ForInStatement(stmt) => stmt.left.span(),
                    AstKind::ForOfStatement(stmt) => stmt.left.span(),
                    _ => return None,
                };
                (target == member.span).then_some(call.span)
            });
            let call =
                valid.ok_or_else(|| diagnostic("Invalid assignment target".into(), Some(pos)))?;
            legacy_call_targets.push(span(call)?);
        }
        let scopes = table
            .scope_descendants_from_root()
            .map(|id| {
                let flags = table.scope_flags(id);
                Scope {
                    parent: table.scope_parent_id(id).map(Idx::index),
                    strict: flags.is_strict_mode(),
                    function: flags.is_function(),
                }
            })
            .collect();
        let mut bindings = Vec::with_capacity(table.symbols_len());
        for id in table.symbol_ids() {
            bindings.push(Binding {
                name: table.symbol_name(id).to_owned(),
                scope: table.symbol_scope_id(id).index(),
                declaration: span(table.symbol_span(id))?,
            });
        }
        let mut declarations = Vec::with_capacity(bindings.len());
        let mut references = Vec::with_capacity(table.references_len());
        for node in semantic.nodes().iter() {
            if let AstKind::BindingIdentifier(ident) = node.kind() {
                let id = ident
                    .symbol_id
                    .get()
                    .ok_or(Error::Internal("missing declaration symbol"))?;
                declarations.push(Declaration {
                    span: span(ident.span)?,
                    scope: node.scope_id().index(),
                    binding: id.index(),
                });
            }
            if let AstKind::IdentifierReference(ident) = node.kind() {
                let id = ident
                    .reference_id
                    .get()
                    .ok_or(Error::Internal("missing reference"))?;
                let reference = table.get_reference(id);
                references.push(Reference {
                    name: ident.name.to_string(),
                    scope: node.scope_id().index(),
                    span: span(ident.span)?,
                    binding: reference.symbol_id().map(Idx::index),
                    read: reference.flags().is_read(),
                    write: reference.flags().is_write(),
                });
            }
        }
        return finish(
            Program {
                legacy_call_targets,
                tokens,
                scopes,
                bindings,
                declarations,
                references,
            },
            semantic.nodes(),
            &span,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn script(text: &str) -> Result<Program, Error> {
        parse(&Source::from_utf8(text.as_bytes()).unwrap(), Goal::Script)
    }
    #[test]
    fn legacy_targets_are_sloppy_calls_only() {
        let text = "/*🦀*/f() = g(); ++h();";
        let program = script(text).unwrap();
        assert_eq!(program.legacy_call_targets, [6..9, 19..22]);
        assert_eq!(
            program
                .references
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["f", "g", "h"]
        );
        assert_eq!(program.tokens.last().unwrap().span, 22..23);
        assert_eq!(program.tokens.len(), 13);
        for invalid in [
            "'use strict'; f() = 1",
            "function f(){'use strict'; g()++}",
            "new F() = 1",
            "a?.()++",
            "f() &&= 2",
            "[f()] = []",
            "(a+b)++",
            "f() = ;",
        ] {
            assert!(
                matches!(script(invalid), Err(Error::Syntax { .. })),
                "{invalid}"
            );
        }
    }
    #[test]
    fn lexical_goals_and_line_breaks() {
        let input = "\u{feff}function f(){return\r\n/a+/g.test('a')} let \\u0078 = `a${4 / 2}`";
        let source = Source::from_utf8(input.as_bytes()).unwrap();
        let p = parse(&source, Goal::Script).unwrap();
        assert!(p.bindings.iter().any(|b| b.name == "x"));
        let raw: Vec<_> = p
            .tokens
            .iter()
            .map(|t| String::from_utf16(t.raw(&source)).unwrap())
            .collect();
        assert!(raw.iter().any(|x| x == "/a+/g"));
        assert!(raw.iter().any(|x| x == "/"));
        assert!(script("throw\n0").is_err());
    }
    #[test]
    fn original_literal_units() {
        let source = Source::from_utf16(&[39, 0xd800, 0xfffd, 39, 59]).unwrap();
        let p = parse(&source, Goal::Script).unwrap();
        assert_eq!(p.tokens[0].raw(&source), &[39, 0xd800, 0xfffd, 39]);
    }
    #[test]
    fn closures_resolve_shadowed_destructured_names() {
        let p = script("let x; function f({x}) {return () => x += y}").unwrap();
        let x = p.references.iter().find(|r| r.name == "x").unwrap();
        assert!(x.read && x.write);
        let binding = &p.bindings[x.binding.unwrap()];
        assert!(p.scopes[binding.scope].function);
        assert_eq!(p.scopes[x.scope].parent, Some(binding.scope));
        assert!(
            p.references
                .iter()
                .any(|r| r.name == "y" && r.binding.is_none())
        );
    }
    #[test]
    fn early_errors_and_module_scope() {
        for invalid in [
            "let x; var x;",
            "class C { m(){return this.#x} }",
            "'use strict'; with({}){}",
            "export const x = 0",
            "let [a,a] = []",
        ] {
            assert!(
                matches!(script(invalid), Err(Error::Syntax { .. })),
                "{invalid}"
            );
        }
        let src = Source::from_utf8(b"import {a} from 'm'; export const b=a;").unwrap();
        let p = parse(&src, Goal::Module).unwrap();
        assert!(p.scopes[0].strict);
        assert!(
            p.references
                .iter()
                .any(|r| r.name == "a" && r.binding.is_some())
        );
    }
    #[test]
    fn limits_are_recoverable() {
        for input in [
            format!("{}1{}", "(".repeat(250), ")".repeat(250)),
            format!("{}1", "!".repeat(8000)),
            format!("{}1", "typeof ".repeat(8000)),
            format!("{}1", "!/*,*/".repeat(8000)),
            format!("f{}", "(1,2)".repeat(8000)),
            format!("/'/;{}1", "!".repeat(8000)),
        ] {
            assert!(matches!(script(&input), Err(Error::Limit { .. })));
        }
        assert!(script(&"x++;".repeat(10000)).is_ok());
        let escaped = r"\u0041".repeat(3000);
        assert!(script(&format!("/[{escaped}]/;")).is_ok());
        assert!(matches!(
            script(&format!("/[{escaped}]/;{}1", "!".repeat(8000))),
            Err(Error::Limit { .. })
        ));
    }
    #[test]
    fn surrogate_ranges_use_original_endpoints() {
        for (left, right, valid) in [
            (0xd800, 0xd801, true),
            (0xd802, 0xd801, false),
            (0xfffd, 0xd801, false),
        ] {
            let mut units: Vec<_> = "/[".encode_utf16().collect();
            units.push(left);
            units.extend(format!("-\\u{right:04X}]/u").encode_utf16());
            let src = Source::from_utf16(&units).unwrap();
            let result = parse(&src, Goal::Script);
            if valid {
                assert_eq!(result.unwrap().tokens[0].raw(&src), units);
            } else {
                assert!(matches!(result, Err(Error::Syntax { .. })));
            }
        }
    }

    #[test]
    fn projected_source_keeps_regexp_rejections() {
        let mut reversed: Vec<_> = "/[\\uD801-".encode_utf16().collect();
        reversed.push(0xd800);
        reversed.extend("]/u".encode_utf16());
        let mut replacement = vec![39, 0xd800, 39, 59];
        replacement.extend("/[\u{fffd}-\\uD801]/u".encode_utf16());
        for units in [reversed, replacement] {
            let source = Source::from_utf16(&units).unwrap();
            assert!(matches!(
                parse(&source, Goal::Script),
                Err(Error::Syntax { .. })
            ));
        }
    }

    #[test]
    fn legacy_loop_keyword_needs_no_space() {
        for text in ["for (f()in {}) {}", "for (f()of []) {}"] {
            let p = script(text).unwrap();
            assert_eq!(p.legacy_call_targets.len(), 1);
            assert_eq!(p.legacy_call_targets[0], 5..8);
            assert_eq!(p.tokens[5].span, 8..10);
            assert_eq!(p.tokens.last().unwrap().span.end as usize, text.len());
        }
    }
    #[test]
    fn mixed_surrogate_atoms_remain_separate() {
        for flags in ["u", "v", ""] {
            for (prefix, raw, suffix) in [
                (r"/[", 0xd800, r"\uDC00-\uE000]/"),
                (r"/[\uD800", 0xdc00, r"-\uE000]/"),
            ] {
                let units: Vec<_> = prefix
                    .encode_utf16()
                    .chain([raw])
                    .chain(suffix.encode_utf16())
                    .chain(flags.encode_utf16())
                    .collect();
                let src = Source::from_utf16(&units).unwrap();
                assert_eq!(
                    parse(&src, Goal::Script).unwrap().tokens[0].raw(&src),
                    units
                );
            }
        }
    }
}

#[test]
fn unicode_boundary_escapes_agree_in_parse_and_compile() {
    for flag in ["u", "v"] {
        for escape in ["A", "z", "Z"] {
            let bad = format!(r"0; /\{escape}/{flag}");
            let src = Source::from_utf8(bad.as_bytes()).unwrap();
            let err = parse(&src, Goal::Script).err().unwrap();
            assert!(matches!(&err,Error::Syntax{at,..} if *at==src.unit_location(3)));
            assert_eq!(Some(err), compile(&src, Goal::Script).err());
            let good = format!(r"0; /\\{escape}/{flag}");
            let src = Source::from_utf8(good.as_bytes()).unwrap();
            parse(&src, Goal::Script).unwrap();
            compile(&src, Goal::Script).unwrap();
        }
    }
}
