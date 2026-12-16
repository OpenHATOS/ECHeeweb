//! Evaluate the CLDR integer range tests on visible decimal digits.
use super::data;
use fixed_decimal::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Discriminants index the six CLDR categories in relative_tables.
pub(super) enum Category {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

#[derive(Debug)]
pub(super) struct Condition(pub u8, pub u32, pub bool, pub &'static [(u32, u32)]);
#[derive(Debug)]
pub(super) struct Rule(pub Category, pub &'static [&'static [Condition]]);
#[derive(Debug)]
pub(super) struct Range(pub Category, pub Category, pub Category);

#[derive(Debug)]
pub(super) struct Rules {
    tests: &'static [Rule],
    ranges: &'static [Range],
}

// Every modulus divides one million and every interval ends below it.
// Keep a high marker plus six digits for arbitrarily large numbers.
fn digits(n: &Decimal, low: i16, high: i16) -> u32 {
    let mut value = 0;
    for i in (low..=high).rev() {
        value = value * 10 + u32::from(n.digit_at(i));
        if value >= 1_000_000 {
            value = 1_000_000 + value % 1_000_000;
        }
    }
    value
}

struct Operands {
    integer: u32,
    visible: u32,
    fraction: u32,
    trimmed: u32,
    exponent: u32,
}
impl Operands {
    fn new(n: &Decimal, exponent: i16) -> Self {
        let point = -exponent;
        let low = *n.magnitude_range().start();
        let high = *n.magnitude_range().end();
        Self {
            integer: digits(n, point, high),
            visible: u32::from((point - low).max(0) as u16),
            fraction: digits(n, low, point - 1),
            trimmed: digits(n, n.nonzero_magnitude_end().min(point), point - 1),
            exponent: exponent as u32,
        }
    }

    fn matches(&self, test: &Condition) -> bool {
        let Condition(operand, modulo, negated, intervals) = *test;
        let mut value = match operand {
            b'n' if self.fraction != 0 => return negated,
            b'n' | b'i' => self.integer,
            b'v' => self.visible,
            b'f' => self.fraction,
            b't' => self.trimmed,
            b'e' => self.exponent,
            _ => return false,
        };
        if modulo != 0 {
            value %= modulo;
        }
        intervals
            .iter()
            .any(|&(lower, upper)| (lower..=upper).contains(&value))
            != negated
    }
}

impl Rules {
    pub(super) fn new(locale: &str, ordinal: bool) -> Self {
        let lookup = if ordinal {
            data::ordinal
        } else {
            data::cardinal
        };
        let mut base = locale;
        let mut tests = None;
        let mut ranges = None;
        loop {
            tests = tests.or_else(|| lookup(base));
            ranges = ranges.or_else(|| data::plural_ranges(base));
            let Some((parent, _)) = base.rsplit_once('-') else {
                break;
            };
            base = parent;
        }
        Self {
            tests: tests.unwrap_or(&[Rule(Category::Other, &[])]),
            ranges: ranges.unwrap_or_default(),
        }
    }
    pub(super) fn categories(&self) -> impl Iterator<Item = Category> + '_ {
        self.tests.iter().map(|rule| rule.0)
    }
    pub(super) fn category_for(&self, n: &Decimal) -> Category {
        self.scaled(n, 0)
    }
    pub(super) fn scaled(&self, n: &Decimal, exponent: i16) -> Category {
        let operands = Operands::new(n, exponent);
        for Rule(category, alternatives) in self.tests {
            if alternatives
                .iter()
                .any(|terms| terms.iter().all(|test| operands.matches(test)))
            {
                return *category;
            }
        }
        Category::Other
    }
    pub(super) fn resolve_range(&self, start: Category, end: Category) -> Category {
        self.ranges
            .iter()
            .find(|r| r.0 == start && r.1 == end)
            .map_or(end, |r| r.2)
    }
}

#[test]
fn cldr_plural_examples() {
    let mut count = 0;
    for &(locale, ordinal, samples, expected) in data::PLURAL_SAMPLES {
        let rules = Rules::new(locale, ordinal);
        for sample in samples.split_ascii_whitespace() {
            let (number, exp) = sample.split_once('c').unwrap_or((sample, "0"));
            let value = number.parse::<Decimal>().unwrap();
            assert_eq!(
                rules.scaled(&value, exp.parse().unwrap()),
                expected,
                "{locale} ordinal={ordinal} {sample}"
            );
            count += 1;
        }
    }
    eprintln!("Checked {count} CLDR plural examples");
}
