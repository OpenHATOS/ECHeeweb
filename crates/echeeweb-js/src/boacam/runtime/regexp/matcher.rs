//! Depth-first ECMAScript pattern execution. Alternatives save explicit
//! continuations so repetition never grows the Rust call stack.
use super::*;
use oxc_regular_expression::ast::*;

type Capture = Option<(usize, usize)>;
pub(super) struct Hit {
    pub ranges: Vec<Capture>,
    pub names: Vec<Option<String>>,
}

#[derive(Clone, Copy)]
struct Mode {
    unicode: bool,
    sets: bool,
    insensitive: bool,
    multi: bool,
    dot_all: bool,
}
fn line(c: u32) -> bool {
    matches!(c, 10 | 13 | 8232 | 8233)
}
pub(super) fn point(input: &[u16], i: usize, unicode: bool) -> Option<(u32, usize)> {
    let unit = *input.get(i)?;
    if unicode
        && (0xd800..=0xdbff).contains(&unit)
        && let Some(&lo @ 0xdc00..=0xdfff) = input.get(i + 1)
    {
        return Some((
            0x10000 + ((unit as u32 - 0xd800) << 10) + (lo as u32 - 0xdc00),
            2,
        ));
    }
    Some((unit.into(), 1))
}
impl Mode {
    fn canonical(self, n: u32) -> u32 {
        let Some(c) = char::from_u32(n).filter(|_| self.insensitive) else {
            return n;
        };
        if self.unicode {
            return icu_casemap::CaseMapper::new().simple_fold(c) as u32;
        }
        let mut upper = c.to_uppercase();
        let first = upper.next().unwrap_or(c);
        if upper.next().is_some() || !c.is_ascii() && first.is_ascii() {
            n
        } else {
            first as u32
        }
    }
    fn word(self, n: u32) -> bool {
        matches!(self.canonical(n),48..=57|65..=90|97..=122|95)
    }
    fn escape(self, k: &CharacterClassEscapeKind, c: u32) -> bool {
        use CharacterClassEscapeKind::*;
        match k {
            D | NegativeD => (48..=57).contains(&c) != matches!(k, NegativeD),
            W | NegativeW => self.word(c) != matches!(k, NegativeW),
            S | NegativeS => {
                u16::try_from(c).is_ok_and(strings::whitespace) != matches!(k, NegativeS)
            }
        }
    }
    fn case_variants(self, c: u32) -> impl Iterator<Item = u32> {
        let mut closure = properties::Closure(Vec::new());
        if self.insensitive
            && let Some(ch) = char::from_u32(c)
        {
            icu_casemap::CaseMapper::new().add_case_closure_to(ch, &mut closure);
        }
        std::iter::once(c)
            .chain(closure.0)
            .filter(move |&v| self.canonical(v) == self.canonical(c))
    }
    fn property(self, p: &UnicodePropertyEscape<'_>, c: u32) -> Js<bool> {
        // In u mode complement the original set before case folding.
        // In v mode complement the folded set.
        let before = p.negative && !self.sets;
        for v in self.case_variants(c) {
            if properties::contains(p, v)? != before {
                return Ok(!(p.negative && self.sets));
            }
        }
        Ok(p.negative && self.sets)
    }
    fn class(self, rt: &mut Runtime, group: &CharacterClass<'_>, c: u32) -> Js<bool> {
        use CharacterClassContents as Item;
        use CharacterClassContentsKind::*;
        let mut found = false;
        for (i, item) in group.body.iter().enumerate() {
            rt.tick()?;
            let yes = match item {
                Item::Character(x) => self.canonical(x.value) == self.canonical(c),
                Item::CharacterClassEscape(x) => self.escape(&x.kind, c),
                Item::CharacterClassRange(x) => self
                    .case_variants(c)
                    .any(|v| (x.min.value..=x.max.value).contains(&v)),
                Item::NestedCharacterClass(x) => self.class(rt, x, c)?,
                Item::UnicodePropertyEscape(p) => self.property(p, c)?,
                Item::ClassStringDisjunction(_) => {
                    return Err(Fault::Unsupported("Unicode string set"));
                }
            };
            found = match group.kind {
                Union => found || yes,
                Intersection => (i == 0 || found) && yes,
                Subtraction => {
                    if i == 0 {
                        yes
                    } else {
                        found && !yes
                    }
                }
            };
        }
        Ok(found != group.negative)
    }
}

#[derive(Clone, Copy)]
enum Task<'a> {
    Choices(&'a [Alternative<'a>]),
    Sequence(&'a [Term<'a>]),
    Atom(&'a Term<'a>),
    Close(usize, usize),
    Repeat(&'a Quantifier<'a>, u64),
    Progress(usize),
    Restore(Mode),
    Assert {
        position: usize,
        reverse: bool,
        positive: bool,
        depth: usize,
        weight: usize,
    },
    Fail,
}

#[derive(Clone)]
struct State<'a> {
    mode: Mode,
    pos: usize,
    reverse: bool,
    captures: Vec<Capture>,
    tasks: Vec<Task<'a>>,
}
impl State<'_> {
    fn weight(&self) -> usize {
        1 + self.tasks.len() + self.captures.len()
    }
}
struct Machine<'a> {
    input: &'a [u16],
    mode: Mode,
    groups: Vec<(u32, Option<&'a str>)>,
}
impl<'a> Machine<'a> {
    fn scan(&mut self, rt: &mut Runtime, body: &'a Disjunction<'a>) -> Js<()> {
        for alt in &body.body {
            for term in &alt.body {
                rt.tick()?;
                let term = if let Term::Quantifier(q) = term {
                    &q.body
                } else {
                    term
                };
                match term {
                    Term::CapturingGroup(g) => {
                        self.groups.push((g.span.start, g.name.as_deref()));
                        self.scan(rt, &g.body)?;
                    }
                    Term::IgnoreGroup(g) => self.scan(rt, &g.body)?,
                    Term::LookAroundAssertion(g) => self.scan(rt, &g.body)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn reference(&self, rt: &mut Runtime, state: &mut State<'a>, index: usize) -> Js<bool> {
        let Some((mut cursor, end)) = *state.captures.get(index).ok_or(Fault::Internal)? else {
            return Ok(true);
        };
        let initial = state.pos;
        if state.reverse {
            let Some(begin) = initial.checked_sub(end - cursor) else {
                return Ok(false);
            };
            state.pos = begin;
        }
        let begin = state.pos;
        while cursor < end {
            rt.tick()?;
            let (a, n) =
                point(&self.input[..end], cursor, self.mode.unicode).ok_or(Fault::Internal)?;
            let Some((b, m)) = point(self.input, state.pos, self.mode.unicode) else {
                return Ok(false);
            };
            if state.mode.canonical(a) != state.mode.canonical(b) {
                return Ok(false);
            }
            cursor += n;
            state.pos += m;
        }
        if state.reverse {
            if state.pos != initial {
                return Ok(false);
            }
            state.pos = begin;
        }
        Ok(true)
    }
    fn atom(&self, rt: &mut Runtime, s: &mut State<'a>, term: &'a Term<'a>) -> Js<bool> {
        let mode = s.mode;
        let next = point(self.input, s.pos, mode.unicode);
        match term {
            Term::Quantifier(q) => s.tasks.push(Task::Repeat(q, 0)),
            Term::CapturingGroup(g) => {
                let i = self
                    .groups
                    .iter()
                    .position(|(start, _)| *start == g.span.start)
                    .ok_or(Fault::Internal)?;
                s.tasks.push(Task::Close(i + 1, s.pos));
                s.tasks.push(Task::Choices(&g.body.body));
            }
            Term::IgnoreGroup(g) => {
                if let Some(flags) = &g.modifiers {
                    s.tasks.push(Task::Restore(mode));
                    let set = |flag, old| {
                        flags.enabling.contains(flag) || (old && !flags.disabling.contains(flag))
                    };
                    s.mode.insensitive = set(Modifier::I, mode.insensitive);
                    s.mode.dot_all = set(Modifier::S, mode.dot_all);
                    s.mode.multi = set(Modifier::M, mode.multi);
                }
                s.tasks.push(Task::Choices(&g.body.body));
            }
            Term::IndexedReference(x) => return self.reference(rt, s, x.index as usize),
            Term::NamedReference(x) => {
                for (i, (_, name)) in self.groups.iter().enumerate() {
                    if *name == Some(x.name.as_str()) && s.captures[i + 1].is_some() {
                        return self.reference(rt, s, i + 1);
                    }
                }
            }
            Term::BoundaryAssertion(x) => {
                use BoundaryAssertionKind::*;
                let prev = s.pos.checked_sub(1).map(|i| self.input[i] as u32);
                return Ok(match x.kind {
                    Start => s.pos == 0 || mode.multi && prev.is_some_and(line),
                    End => next.is_none() || mode.multi && next.is_some_and(|(c, _)| line(c)),
                    Boundary | NegativeBoundary => {
                        let change = prev.is_some_and(|c| mode.word(c))
                            != next.is_some_and(|(c, _)| mode.word(c));
                        change != matches!(x.kind, NegativeBoundary)
                    }
                    _ => return Err(Fault::Unsupported("regular expression boundary")),
                });
            }
            _ => {
                let current = if s.reverse {
                    if s.pos == 0 {
                        return Ok(false);
                    }
                    let width = if s.pos >= 2
                        && point(self.input, s.pos - 2, mode.unicode).is_some_and(|(_, w)| w == 2)
                    {
                        2
                    } else {
                        1
                    };
                    point(&self.input[..s.pos], s.pos - width, mode.unicode)
                } else {
                    next
                };
                let Some((c, width)) = current else {
                    return Ok(false);
                };
                let ok = match term {
                    Term::Character(x) => mode.canonical(x.value) == mode.canonical(c),
                    Term::Dot(_) => mode.dot_all || !line(c),
                    Term::CharacterClassEscape(x) => mode.escape(&x.kind, c),
                    Term::CharacterClass(x) => mode.class(rt, x, c)?,
                    Term::UnicodePropertyEscape(p) => mode.property(p, c)?,
                    _ => return Err(Fault::Unsupported("regular expression atom")),
                };
                if !ok {
                    return Ok(false);
                }
                if s.reverse {
                    s.pos -= width
                } else {
                    s.pos += width
                }
            }
        }
        Ok(true)
    }
    fn attempt(
        &self,
        rt: &mut Runtime,
        body: &'a Disjunction<'a>,
        start: usize,
    ) -> Js<Option<Hit>> {
        let mut state = State {
            mode: self.mode,
            pos: start,
            reverse: false,
            captures: vec![None; self.groups.len() + 1],
            tasks: vec![Task::Choices(&body.body)],
        };
        let mut saved: Vec<State<'a>> = Vec::new();
        let mut weight = 0;
        loop {
            rt.tick()?;
            if weight + state.weight() > rt.limits.operands {
                return Err(Fault::Limit("regular expression states"));
            }
            let Some(task) = state.tasks.pop() else {
                state.captures[0] = Some((start, state.pos));
                return Ok(Some(Hit {
                    ranges: state.captures,
                    names: self
                        .groups
                        .iter()
                        .map(|(_, name)| name.map(str::to_owned))
                        .collect(),
                }));
            };
            let mut fallback = None;
            let ok = match task {
                Task::Choices(alts) => {
                    let (first, rest) = alts.split_first().ok_or(Fault::Internal)?;
                    if !rest.is_empty() {
                        let mut other = state.clone();
                        other.tasks.push(Task::Choices(rest));
                        fallback = Some(other);
                    }
                    state.tasks.push(Task::Sequence(&first.body));
                    true
                }
                Task::Sequence(terms) => {
                    let part = if state.reverse {
                        terms.split_last()
                    } else {
                        terms.split_first()
                    };
                    if let Some((first, rest)) = part {
                        if !rest.is_empty() {
                            state.tasks.push(Task::Sequence(rest))
                        }
                        state.tasks.push(Task::Atom(first));
                    }
                    true
                }
                Task::Atom(Term::LookAroundAssertion(assertion)) => {
                    use LookAroundAssertionKind::*;
                    let positive = matches!(assertion.kind, Lookahead | Lookbehind);
                    let mut other = state.clone();
                    if positive {
                        other.tasks.push(Task::Fail)
                    }
                    fallback = Some(other);
                    state.tasks.push(Task::Assert {
                        position: state.pos,
                        reverse: state.reverse,
                        positive,
                        depth: saved.len(),
                        weight,
                    });
                    state.reverse = matches!(assertion.kind, Lookbehind | NegativeLookbehind);
                    state.tasks.push(Task::Choices(&assertion.body.body));
                    true
                }
                Task::Assert {
                    position,
                    reverse,
                    positive,
                    depth,
                    weight: prior,
                } => {
                    // The first match commits the assertion. Later failure
                    // cannot revisit any choice inside the assertion.
                    saved.truncate(depth);
                    weight = prior;
                    state.pos = position;
                    state.reverse = reverse;
                    positive
                }
                Task::Fail => false,
                Task::Restore(mode) => {
                    state.mode = mode;
                    true
                }
                Task::Atom(t) => self.atom(rt, &mut state, t)?,
                Task::Close(i, from) => {
                    state.captures[i] = Some((from.min(state.pos), from.max(state.pos)));
                    true
                }
                Task::Progress(from) => state.pos != from,
                Task::Repeat(q, count) => {
                    if q.max != Some(count) {
                        if count >= q.min {
                            fallback = Some(state.clone());
                        }
                        for (i, (start, _)) in self.groups.iter().enumerate() {
                            if (q.span.start..q.span.end).contains(start) {
                                state.captures[i + 1] = None
                            }
                        }
                        state.tasks.push(Task::Repeat(q, count + 1));
                        if count >= q.min {
                            state.tasks.push(Task::Progress(state.pos))
                        }
                        state.tasks.push(Task::Atom(&q.body));
                        if !q.greedy
                            && let Some(other) = &mut fallback
                        {
                            std::mem::swap(&mut state, other)
                        }
                    }
                    true
                }
            };
            if let Some(other) = fallback {
                weight += other.weight();
                saved.push(other)
            }
            if !ok {
                let Some(other) = saved.pop() else {
                    return Ok(None);
                };
                weight -= other.weight();
                state = other;
            }
        }
    }
}
pub(super) fn find(
    rt: &mut Runtime,
    re: &super::Pattern,
    input: &[u16],
    mut start: usize,
) -> Js<Option<Hit>> {
    if start > input.len() {
        return Ok(None);
    }
    rt.charge_pattern(re.raw.len())?;
    let arena = Allocator::default();
    let text = V::String(re.raw.clone()).display();
    let parsed = LiteralParser::new(&arena, &text, Some(&re.flags), Default::default())
        .parse()
        .map_err(|_| syntax())?;
    let mode = Mode {
        sets: re.flags.contains('v'),
        unicode: re.flags.contains(['u', 'v']),
        insensitive: re.flags.contains('i'),
        multi: re.flags.contains('m'),
        dot_all: re.flags.contains('s'),
    };
    let mut machine = Machine {
        mode,
        input,
        groups: Vec::new(),
    };
    machine.scan(rt, &parsed.body)?;
    if mode.unicode && start > 0 && point(input, start - 1, true).is_some_and(|(_, n)| n == 2) {
        start -= 1
    }
    loop {
        if let Some(hit) = machine.attempt(rt, &parsed.body, start)? {
            return Ok(Some(hit));
        }
        if re.flags.contains('y') || start == input.len() {
            return Ok(None);
        }
        start += point(input, start, mode.unicode).ok_or(Fault::Internal)?.1;
    }
}
