//! Compare matcher predicates with the Unicode 18 tables from tools/unicode_escapes.py.
//! This test does not run the JavaScript harness or count as script coverage.
use super::*;

fn check(line: &str) -> usize {
    let mut fields = line.split('\t');
    let path = fields.next().unwrap();
    let class = path.starts_with("character-class-");
    let literals = fields.next().unwrap();
    let codes: Vec<u32> = fields
        .next()
        .unwrap()
        .split(',')
        .flat_map(|range| {
            let (lo, hi) = range.split_once('-').unwrap();
            lo.parse::<u32>().unwrap()..=hi.parse::<u32>().unwrap()
        })
        .collect();
    assert!(!codes.is_empty(), "{path}");
    let mut patterns = 0;
    for literal in literals.split_whitespace() {
        let (pattern, flags) = literal.rsplit_once('/').unwrap();
        let mode = Mode {
            unicode: !flags.is_empty(),
            sets: flags == "v",
            insensitive: false,
            multi: false,
            dot_all: false,
        };
        let arena = Allocator::default();
        let parsed = LiteralParser::new(&arena, pattern, Some(flags), Default::default())
            .parse()
            .unwrap();
        let term = match parsed.body.body[0].body.as_slice() {
            [
                Term::BoundaryAssertion(_),
                Term::Quantifier(q),
                Term::BoundaryAssertion(_),
            ] => &q.body,
            [atom] if class => atom,
            _ => panic!("{literal}"),
        };
        match term {
            Term::UnicodePropertyEscape(p) if !class => {
                for &c in &codes {
                    assert!(
                        matches!(mode.property(p, c), Ok(true)),
                        "{path} {literal} U+{c:X}"
                    );
                }
            }
            Term::CharacterClassEscape(x) if class => {
                let expected = path.ends_with("-positive-cases");
                for &c in &codes {
                    if !mode.unicode && c > 0xffff {
                        for unit in char::from_u32(c).unwrap().encode_utf16(&mut [0; 2]) {
                            assert_eq!(
                                mode.escape(&x.kind, (*unit).into()),
                                expected,
                                "{path} U+{c:X}"
                            );
                        }
                    } else {
                        assert_eq!(mode.escape(&x.kind, c), expected, "{path} U+{c:X}");
                    }
                }
            }
            _ => panic!("{literal}"),
        }
        patterns += 1;
    }
    assert!(patterns > 0, "{path}");
    patterns
}

#[test]
#[ignore = "requires the pinned Unicode tables"]
fn unicode_escape_tables() {
    let data = std::fs::read_to_string(std::env::var_os("BOACAM_ESCAPE_TABLES").unwrap()).unwrap();
    let rows: Vec<_> = data.lines().collect();
    assert_eq!(rows.len(), 893);
    let total = std::thread::scope(|scope| {
        let workers: Vec<_> = rows
            .chunks(149)
            .map(|chunk| scope.spawn(move || chunk.iter().map(|line| check(line)).sum::<usize>()))
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .sum::<usize>()
    });
    assert_eq!(total, 3527);
    println!("Unicode 18: {} range tables, {total} patterns", rows.len());
}
