//! Owned stack code. Each block consumes an empty stack and produces one
//! result or an abrupt completion. Eval runs a child immediately. Closure
//! passes a suspended child to a structured operation, e.g. a loop body or
//! finally clause. A block return is distinct from a JavaScript return.
use super::{
    Goal, Program, Span,
    verify::{FlowError, verify_flow},
};
use oxc_ast::ast::{
    AssignmentOperator, BinaryOperator, ImportPhase, MethodDefinitionKind, ObjectMethodKind,
    UnaryOperator, UpdateOperator, VariableDeclarationKind,
};

#[derive(Debug, Clone)]
pub struct Instruction {
    pub span: Span,
    pub op: Op,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Constant(u32),
    /// Produce a Reference Record without GetValue. A deferred consumer
    /// can use it for assignment, delete, a call receiver or typeof.
    Resolve(u32),
    Store(u32),
    Closure(u32),
    /// Run the block, applying GetValue to a normal reference result.
    Eval(u32),
    /// Parentheses preserve a reference, including its receiver.
    Forward(u32),
    Apply {
        operation: Operation,
        argc: u32,
    },
    Pop,
    Dup,
    Jump(u32),
    JumpIfFalse(u32),
    JumpIfTrue(u32),
    JumpIfNotNullish(u32),
    Return,
    Throw,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// Empty completion, distinct from an explicit undefined result.
    Empty,
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    /// Literal spellings use original UTF-16, including escapes and delimiters.
    String(Vec<u16>),
    BigInt(Vec<u16>),
    RegExp(Vec<u16>),
    Template {
        raw: Vec<u16>,
        valid: bool,
    },
    Property(String),
    Private(String),
    Label(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub spelling: String,
    pub binding: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    /// Retain the preceding value if the next completion is empty.
    UpdateEmpty,
    Add,
    Binary(BinaryOperator),
    Unary(UnaryOperator),
    This,
    Super,
    ImportMeta,
    NewTarget,
    /// Convert the value to a JS return completion for the enclosing function.
    FunctionReturn,
    ReferenceError,
    Deferred(Action),
}

/// Each operand is a verified child block, in grammar order. The operation
/// determines evaluation order and which operands are references or bodies.
/// This keeps conditional side effects, loop iterations and exception paths
/// out of the eager operand evaluation path.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Bind(u32),
    /// A declaration produces an empty completion after initialization.
    Declare(VariableDeclarationKind),
    Declarator,
    /// Evaluate a statement list with UpdateEmpty between statements.
    Block,
    StaticBlock,
    Array,
    Hole,
    Object,
    Spread,
    Property {
        computed: bool,
        shorthand: bool,
    },
    ObjectMethod {
        kind: ObjectMethodKind,
        computed: bool,
    },
    /// Alternating literal segments and substitution expressions.
    Template,
    Tag,
    Member {
        computed: bool,
        optional: bool,
        private: bool,
    },
    Call {
        optional: bool,
    },
    Construct,
    Chain,
    Assign(AssignmentOperator),
    Update {
        operator: UpdateOperator,
        prefix: bool,
    },
    UnaryReference(UnaryOperator),
    PrivateIn,
    ArrayTarget,
    ObjectTarget,
    RestTarget,
    DefaultTarget,
    ShorthandTarget,
    PropertyTarget {
        computed: bool,
    },
    ArrayPattern,
    ObjectPattern,
    DefaultBinding,
    BindingProperty {
        computed: bool,
        shorthand: bool,
    },
    RestBinding,
    While,
    DoWhile,
    For {
        init: bool,
        test: bool,
        update: bool,
    },
    ForIn,
    ForOf {
        asynchronous: bool,
    },
    Break,
    Continue,
    With,
    Switch,
    Case {
        test: bool,
    },
    Label,
    Try {
        catch: bool,
        finally: bool,
    },
    Catch,
    CatchParameter,
    Debugger,
    Function {
        declaration: bool,
        generator: bool,
        asynchronous: bool,
    },
    Arrow {
        asynchronous: bool,
        expression: bool,
    },
    Parameters,
    Parameter,
    RestParameter,
    FunctionBody,
    Yield {
        delegate: bool,
    },
    Await,
    Class {
        declaration: bool,
        named: bool,
        extends: bool,
    },
    ClassBody,
    Method {
        kind: MethodDefinitionKind,
        computed: bool,
        is_static: bool,
    },
    Field {
        computed: bool,
        is_static: bool,
    },
    Accessor {
        computed: bool,
        is_static: bool,
    },
    Decorator,
    DynamicImport(Option<ImportPhase>),
    Import(Option<ImportPhase>),
    ImportName,
    ImportDefault,
    ImportNamespace,
    Attributes,
    Attribute,
    Export,
    ExportNames,
    ExportFrom,
    ExportDefault,
    ExportAll,
    ExportName,
}

impl Operation {
    pub(super) fn valid_arity(&self, n: u32) -> bool {
        use Action::*;
        match self {
            Self::UpdateEmpty | Self::Add | Self::Binary(_) => n == 2,
            Self::Unary(_) | Self::FunctionReturn | Self::ReferenceError => n == 1,
            Self::This | Self::Super | Self::ImportMeta | Self::NewTarget => n == 0,
            Self::Deferred(action) => match action {
                Bind(_) | Hole | Debugger => n == 0,
                Spread
                | Chain
                | RestTarget
                | RestBinding
                | CatchParameter
                | RestParameter
                | Await
                | ImportDefault
                | ImportNamespace
                | Export
                | ExportDefault
                | Decorator
                | UnaryReference(_)
                | Update { .. } => n == 1,
                Property { .. }
                | ObjectMethod { .. }
                | Tag
                | Member { .. }
                | Assign(_)
                | PrivateIn
                | DefaultTarget
                | PropertyTarget { .. }
                | DefaultBinding
                | BindingProperty { .. }
                | While
                | DoWhile
                | With
                | Label
                | Arrow { .. }
                | Attribute
                | ImportName
                | ExportName => n == 2,
                ForIn | ForOf { .. } => n == 3,
                For { init, test, update } => {
                    n == 1 + u32::from(*init) + u32::from(*test) + u32::from(*update)
                }
                Try { catch, finally } => {
                    (*catch || *finally) && n == 1 + u32::from(*catch) + u32::from(*finally)
                }
                Class { named, extends, .. } => n >= 1 + u32::from(*named) + u32::from(*extends),
                Break | Continue | Yield { delegate: false } => n <= 1,
                Yield { delegate: true } => n == 1,
                Declarator | ShorthandTarget | Catch | Parameter | DynamicImport(_) => {
                    (1..=2).contains(&n)
                }
                Function { .. } => (2..=3).contains(&n),
                Method { .. } => n >= 2,
                Field { .. }
                | Accessor { .. }
                | Declare(_)
                | Call { .. }
                | Construct
                | Switch
                | Import(_)
                | ExportFrom
                | ExportAll => n >= 1,
                Template => n % 2 == 1,
                Case { test } => n >= u32::from(*test),
                Block | StaticBlock | Array | Object | ArrayTarget | ObjectTarget
                | ArrayPattern | ObjectPattern | Parameters | FunctionBody | ClassBody
                | Attributes | ExportNames => true,
            },
        }
    }
}

#[derive(Debug)]
pub struct Block {
    pub scope: usize,
    pub code: Vec<Instruction>,
    pub peak: u32,
}

/// Construction is private. No mutable access to code or its pools escapes
/// verification. The unit owns the original UTF-16 text for Function.prototype.toString.
/// No pointer refers to the parser arena or a JS heap.
#[derive(Debug)]
pub struct Bytecode {
    goal: Goal,
    pub(super) arguments_used: Vec<bool>,
    metadata: Program,
    constants: Vec<Constant>,
    names: Vec<Name>,
    blocks: Vec<Block>,
    source: Box<[u16]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationError {
    InvalidMetadata,
    InvalidBlock(usize),
    Flow { block: usize, reason: FlowError },
}
impl Bytecode {
    pub fn goal(&self) -> Goal {
        self.goal
    }
    pub fn metadata(&self) -> &Program {
        &self.metadata
    }
    pub fn constants(&self) -> &[Constant] {
        &self.constants
    }
    pub fn names(&self) -> &[Name] {
        &self.names
    }
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
    pub fn source_len(&self) -> u32 {
        self.source.len() as u32
    }
    pub(super) fn source_text(&self, id: u32) -> Option<&[u16]> {
        let span = &self.blocks.get(id as usize)?.code.first()?.span;
        self.source.get(span.start as usize..span.end as usize)
    }
    pub(super) fn checked(
        goal: Goal,
        metadata: Program,
        constants: Vec<Constant>,
        names: Vec<Name>,
        mut blocks: Vec<Block>,
        source: Box<[u16]>,
    ) -> Result<Self, VerificationError> {
        use VerificationError::*;
        let source_len = u32::try_from(source.len()).map_err(|_| InvalidMetadata)?;
        let bad_span = |s: &Span| s.start > s.end || s.end > source_len;
        let bad_binding = |name: &str, slot: Option<usize>| {
            slot.is_some_and(|i| metadata.bindings.get(i).is_none_or(|b| b.name != name))
        };
        if blocks.is_empty()
            || metadata.scopes.is_empty()
            || metadata
                .scopes
                .iter()
                .enumerate()
                .any(|(i, s)| match s.parent {
                    Some(p) => p >= i,
                    None => i != 0,
                })
            || metadata
                .bindings
                .iter()
                .any(|b| b.scope >= metadata.scopes.len() || bad_span(&b.declaration))
            || metadata.references.iter().any(|r| {
                r.scope >= metadata.scopes.len()
                    || bad_span(&r.span)
                    || bad_binding(&r.name, r.binding)
            })
            || metadata.tokens.iter().any(|t| bad_span(&t.span))
            || metadata.legacy_call_targets.iter().any(bad_span)
            || names.iter().any(|n| bad_binding(&n.spelling, n.binding))
        {
            return Err(InvalidMetadata);
        }
        let count = blocks.len();
        let mut linked = vec![false; count];
        linked[0] = true;
        // Reference records and blocks use the same semantic node order.
        // Compare identities as well as spelling, including unbound names.
        let mut declarations = metadata.declarations.iter();
        let mut references = metadata.references.iter();
        for i in 0..count {
            let block = &mut blocks[i];
            if !linked[i] || block.scope >= metadata.scopes.len() {
                return Err(InvalidBlock(i));
            }
            block.peak = verify_flow(&block.code, source_len, constants.len(), names.len(), count)
                .map_err(|reason| Flow { block: i, reason })?;
            let block = &blocks[i];
            // Suspended blocks never share a stack with ordinary values.
            // Require the entire block to be closures, one consumer, and a
            // return. No jump may enter partway through the argument list.
            let mut delayed = 0;
            for (pc, ins) in block.code.iter().enumerate() {
                if let Op::Eval(child) | Op::Forward(child) | Op::Closure(child) = ins.op {
                    // Acyclic, single-owner block tree. Runtime recursion is
                    // via calls, never via the evaluator's block dispatch.
                    if child as usize <= i || std::mem::replace(&mut linked[child as usize], true) {
                        return Err(InvalidBlock(i));
                    }
                }
                match &ins.op {
                    Op::Resolve(slot) => {
                        let name = &names[*slot as usize];
                        let r = references.next().ok_or(InvalidBlock(i))?;
                        if r.scope != block.scope
                            || r.span != ins.span
                            || name.binding != r.binding
                            || name.spelling != r.name
                            || delayed != 0
                        {
                            return Err(InvalidBlock(i));
                        }
                    }
                    Op::Closure(_) => delayed += 1,
                    Op::Apply {
                        operation: Operation::Deferred(action),
                        argc,
                    } => {
                        if delayed != *argc
                            || delayed as usize != pc
                            || pc + 2 != block.code.len()
                            || !matches!(block.code[pc + 1].op, Op::Return)
                            || !valid_children(action, &block.code[..pc], &blocks, &constants)
                        {
                            return Err(InvalidBlock(i));
                        }
                        if let Action::Bind(slot) = action {
                            let declaration = declarations.next().ok_or(InvalidBlock(i))?;
                            let name = names.get(*slot as usize).ok_or(InvalidBlock(i))?;
                            if name.binding != Some(declaration.binding)
                                || declaration.span != ins.span
                                || declaration.scope != block.scope
                            {
                                return Err(InvalidBlock(i));
                            }
                        }
                        delayed = 0;
                    }
                    _ if delayed > 0 => return Err(InvalidBlock(i)),
                    _ => {}
                }
            }
        }
        if references.next().is_some() || declarations.next().is_some() {
            return Err(InvalidMetadata);
        }
        // Direct eval and arrows can read the enclosing arguments. Propagate
        // that possibility once so calls need no scan of the source.
        let mut arguments_used = vec![false; metadata.scopes.len()];
        for reference in &metadata.references {
            if matches!(reference.name.as_str(), "arguments" | "eval") {
                arguments_used[reference.scope] = true
            }
        }
        for (i, scope) in metadata.scopes.iter().enumerate().rev() {
            if arguments_used[i]
                && let Some(parent) = scope.parent
            {
                arguments_used[parent] = true
            }
        }
        Ok(Self {
            arguments_used,
            goal,
            metadata,
            constants,
            names,
            blocks,
            source,
        })
    }
}

// The flow pass has already checked every child index. Check the
// operand roles that cannot be inferred from stack depth alone.
fn valid_children(
    action: &Action,
    args: &[Instruction],
    blocks: &[Block],
    constants: &[Constant],
) -> bool {
    // Template operands interleave two ordered lists. All other
    // operations consume one list in semantic node order.
    let mut previous = [None; 2];
    for (slot, arg) in args.iter().enumerate() {
        let Op::Closure(child) = arg.op else {
            return false;
        };
        let role = if matches!(action, Action::Template) {
            let literal = matches!(blocks[child as usize].code.as_slice(),
                [Instruction{op:Op::Constant(k),..},Instruction{op:Op::Return,..}]
                    if matches!(constants.get(*k as usize),Some(Constant::Template { .. })));
            if literal != (slot % 2 == 0) {
                return false;
            }
            slot % 2
        } else {
            0
        };
        if previous[role].is_some_and(|last| child <= last) {
            return false;
        }
        previous[role] = Some(child);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boacam::{Error, Source, compile};

    fn script(s: &str) -> Bytecode {
        let source = Source::from_utf8(s.as_bytes()).unwrap();
        compile(&source, Goal::Script).unwrap()
    }

    fn check(unit: Bytecode) -> Result<Bytecode, VerificationError> {
        Bytecode::checked(
            unit.goal,
            unit.metadata,
            unit.constants,
            unit.names,
            unit.blocks,
            unit.source,
        )
    }

    fn ops(unit: &Bytecode) -> impl Iterator<Item = &Op> {
        unit.blocks()
            .iter()
            .flat_map(|b| b.code.iter().map(|i| &i.op))
    }

    #[test]
    fn code_outlives_input_and_preserves_literal_spans() {
        fn isolated() -> Bytecode {
            let mut units: Vec<_> = "/*🦀*/\r\n".encode_utf16().collect();
            units.extend([39, 0xd800, 0xfffd, 39, 59]);
            compile(&Source::from_utf16(&units).unwrap(), Goal::Script).unwrap()
        }
        fn owned<T: Send + Sync + 'static>() {}
        owned::<Bytecode>();
        let unit = isolated();
        let slot = unit
            .constants()
            .iter()
            .position(|c| c == &Constant::String(vec![39, 0xd800, 0xfffd, 39]))
            .unwrap();
        let literal = unit
            .blocks()
            .iter()
            .flat_map(|b| &b.code)
            .find(|i| i.op == Op::Constant(slot as u32))
            .unwrap();
        assert_eq!(literal.span, 8..12);
        assert_eq!(unit.source_len(), 13);
    }

    #[test]
    fn eager_operands_are_left_to_right_and_branches_skip_the_other_path() {
        let unit = script("x + y ? a && b : c ?? d");
        let binary = unit
            .blocks
            .iter()
            .find(|b| {
                b.code.iter().any(|i| {
                    matches!(
                        i.op,
                        Op::Apply {
                            operation: Operation::Add,
                            argc: 2
                        }
                    )
                })
            })
            .unwrap();
        assert_eq!(binary.peak, 2);
        for (i, expected) in ["x", "y"].into_iter().enumerate() {
            let Op::Eval(slot) = binary.code[i].op else {
                panic!()
            };
            let Op::Resolve(id) = unit.blocks[slot as usize].code[0].op else {
                panic!()
            };
            assert_eq!(unit.names[id as usize].spelling, expected);
        }
        let branch = unit
            .blocks
            .iter()
            .find(|b| b.code.iter().any(|i| i.op == Op::JumpIfFalse(4)))
            .unwrap();
        assert_eq!(branch.code[3].op, Op::Jump(5));
        assert_eq!(branch.code[5].op, Op::Return);
        assert!(ops(&unit).any(|op| *op == Op::JumpIfFalse(5)));
        assert!(ops(&unit).any(|op| *op == Op::JumpIfNotNullish(5)));
    }

    #[test]
    fn scopes_closures_loops_and_handlers_have_independent_blocks() {
        let unit = script(
            "let x; function f(x) { while(x) {try { return () => x } finally { x-- }} throw 1 }",
        );
        let local = unit
            .metadata
            .bindings
            .iter()
            .position(|b| b.name == "x" && b.scope != 0)
            .unwrap();
        assert!(ops(&unit).any(
            |op| matches!(op,Op::Resolve(id) if unit.names[*id as usize].binding==Some(local))
        ));
        for expected in [
            Action::While,
            Action::Try {
                catch: false,
                finally: true,
            },
            Action::Arrow {
                asynchronous: false,
                expression: true,
            },
        ] {
            assert!(ops(&unit).any(
                |op| matches!(op,Op::Apply{operation:Operation::Deferred(a),..} if a==&expected)
            ));
        }
        assert!(ops(&unit).any(|op| *op == Op::Throw));
        assert!(ops(&unit).any(|op| matches!(
            op,
            Op::Apply {
                operation: Operation::FunctionReturn,
                ..
            }
        )));
    }

    #[test]
    fn module_links_are_deferred() {
        let unit = compile(
            &Source::from_utf8(b"import {a} from 'm'; export const b=await a;").unwrap(),
            Goal::Module,
        )
        .unwrap();
        assert_eq!(unit.goal(), Goal::Module);
        for expected in [Action::Import(None), Action::Export, Action::Await] {
            assert!(ops(&unit).any(
                |op| matches!(op,Op::Apply{operation:Operation::Deferred(a),..} if a==&expected)
            ));
        }
    }

    #[test]
    fn legacy_target_aborts_before_assignment_rhs() {
        let unit = script("f() = g()");
        let assign = unit
            .blocks
            .iter()
            .find(|b| {
                b.code.iter().any(|i| {
                    matches!(
                        i.op,
                        Op::Apply {
                            operation: Operation::Deferred(Action::Assign(_)),
                            ..
                        }
                    )
                })
            })
            .unwrap();
        let Op::Closure(target) = assign.code[0].op else {
            panic!()
        };
        assert!(matches!(assign.code[1].op, Op::Closure(_)));
        assert!(unit.blocks[target as usize].code.iter().any(|i| matches!(
            i.op,
            Op::Apply {
                operation: Operation::ReferenceError,
                ..
            }
        )));
    }

    #[test]
    fn rejects_cycles_or_unowned_children() {
        for forged in [Op::Eval(0), Op::Constant(0)] {
            let mut unit = script("1");
            unit.blocks[0].code[1].op = forged;
            assert!(matches!(
                check(unit),
                Err(VerificationError::InvalidBlock(_))
            ));
        }
    }

    #[test]
    fn rejects_invalid_tables_and_substituted_eager_argument() {
        let mut unit = script("let x = 2; x");
        unit.metadata.bindings[0].scope = usize::MAX;
        assert_eq!(check(unit).unwrap_err(), VerificationError::InvalidMetadata);
        let mut unit = script("let x = 2; x");
        unit.names[0].binding = Some(usize::MAX);
        assert_eq!(check(unit).unwrap_err(), VerificationError::InvalidMetadata);
        let mut unit = script("f(1)");
        let arg = unit
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.code)
            .find(|i| matches!(i.op, Op::Closure(_)))
            .unwrap();
        let Op::Closure(index) = arg.op else { panic!() };
        arg.op = Op::Eval(index);
        assert!(matches!(
            check(unit),
            Err(VerificationError::InvalidBlock(_))
        ));
    }

    #[test]
    fn compile_depth_is_recoverable() {
        let input = format!("{}a", "!".repeat(520));
        let source = Source::from_utf8(input.as_bytes()).unwrap();
        assert!(matches!(
            compile(&source, Goal::Script),
            Err(Error::Limit {
                resource: "bytecode nesting",
                ..
            })
        ));
        assert!(check(script("1 + 2")).is_ok());
    }

    #[test]
    fn references_survive_parentheses_and_deferred_consumers() {
        let unit = script("x=1; x++; delete x; typeof (missing)");
        let mut references = 0;
        for block in &unit.blocks {
            let Some(Action::Assign(_) | Action::UnaryReference(_) | Action::Update { .. }) =
                block.code.iter().find_map(|ins| match &ins.op {
                    Op::Apply {
                        operation: Operation::Deferred(a),
                        ..
                    } => Some(a),
                    _ => None,
                })
            else {
                continue;
            };
            let Op::Closure(slot) = block.code[0].op else {
                panic!()
            };
            let target = &unit.blocks[slot as usize].code[0].op;
            let target = if let Op::Forward(inner) = target {
                &unit.blocks[*inner as usize].code[0].op
            } else {
                target
            };
            assert!(matches!(target, Op::Resolve(_)));
            references += 1;
        }
        assert_eq!(references, 4);
        assert!(
            unit.names
                .iter()
                .any(|n| n.spelling == "missing" && n.binding.is_none())
        );
    }

    #[test]
    fn statement_list_keeps_empty_distinct_from_undefined() {
        let unit = script("1; ; var a;");
        let entry = &unit.blocks[0].code;
        assert_eq!(
            entry
                .iter()
                .filter(|ins| matches!(
                    ins.op,
                    Op::Apply {
                        operation: Operation::UpdateEmpty,
                        argc: 2
                    }
                ))
                .count(),
            3
        );
        assert!(unit.constants.contains(&Constant::Empty));
        assert!(unit.constants.contains(&Constant::Undefined));
    }

    #[test]
    fn template_parts_and_substitutions_alternate() {
        let unit = script("`a${x}b${y}c`");
        let template = unit
            .blocks
            .iter()
            .find(|b| {
                b.code.iter().any(|i| {
                    matches!(
                        i.op,
                        Op::Apply {
                            operation: Operation::Deferred(Action::Template),
                            argc: 5
                        }
                    )
                })
            })
            .unwrap();
        for (i, ins) in template.code[..5].iter().enumerate() {
            let Op::Closure(slot) = ins.op else { panic!() };
            let part = &unit.blocks[slot as usize].code[0].op;
            assert_eq!(matches!(part, Op::Resolve(_)), i % 2 == 1);
        }
    }

    #[test]
    fn nesting_error_uses_original_units_after_legacy_repair() {
        let suffix = "!".repeat(520);
        let offset = |prefix: &str| {
            let input = format!("{prefix}\n{suffix}a");
            let src = Source::from_utf8(input.as_bytes()).unwrap();
            let Err(Error::Limit {
                at,
                resource: "bytecode nesting",
            }) = compile(&src, Goal::Script)
            else {
                panic!()
            };
            assert_eq!(at.line, 2);
            at.column
        };
        assert_eq!(offset("f() = 0; /*🦀*/"), offset("0;"));
    }

    #[test]
    fn reject_forged_delegation() {
        let mut unit = script("function* f(){ yield; yield 1; yield* items; }");
        let op = unit
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.code)
            .find(|i| {
                matches!(
                    i.op,
                    Op::Apply {
                        operation: Operation::Deferred(Action::Yield { delegate: false }),
                        argc: 0
                    }
                )
            })
            .unwrap();
        op.op = Op::Apply {
            operation: Operation::Deferred(Action::Yield { delegate: true }),
            argc: 0,
        };
        assert!(matches!(
            check(unit),
            Err(VerificationError::Flow {
                reason: FlowError::Arity { .. },
                ..
            })
        ));
    }

    #[test]
    fn reject_shadow_binding_substitution() {
        let mut unit = script("let x=1; {let x=2; x;}");
        let outer = unit
            .metadata
            .bindings
            .iter()
            .position(|b| b.scope == 0)
            .unwrap();
        let slot = ops(&unit)
            .find_map(|op| {
                if let Op::Resolve(id) = op {
                    Some(*id as usize)
                } else {
                    None
                }
            })
            .unwrap();
        assert_ne!(unit.names[slot].binding, Some(outer));
        unit.names[slot].binding = Some(outer);
        assert!(check(unit).is_err());
    }

    #[test]
    fn reject_unbound_declaration() {
        let mut unit = script("let x=1; y;");
        let unbound = unit.names.iter().position(|n| n.binding.is_none()).unwrap();
        let slot = unit
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.code)
            .find_map(|i| match &mut i.op {
                Op::Apply {
                    operation: Operation::Deferred(Action::Bind(id)),
                    ..
                } => Some(id),
                _ => None,
            })
            .unwrap();
        *slot = unbound as u32;
        assert!(check(unit).is_err());
    }

    #[test]
    fn reject_swapped_template_operands() {
        for first in 0..5 {
            for second in first + 1..5 {
                let mut unit = script("`a${x}b${y}c`");
                let template = unit
                    .blocks
                    .iter_mut()
                    .find(|b| {
                        b.code.iter().any(|i| {
                            matches!(
                                i.op,
                                Op::Apply {
                                    operation: Operation::Deferred(Action::Template),
                                    ..
                                }
                            )
                        })
                    })
                    .unwrap();
                template.code.swap(first, second);
                assert!(check(unit).is_err(), "accepted swap {first} and {second}");
            }
        }
    }

    #[test]
    fn if_converts_empty_branch_to_undefined() {
        for text in ["1; if(true);", "1; if(false) 2; else ;"] {
            let unit = script(text);
            let block = unit
                .blocks
                .iter()
                .find(|b| {
                    b.code
                        .iter()
                        .any(|ins| matches!(ins.op, Op::JumpIfFalse(_)))
                })
                .unwrap();
            let Op::Constant(slot) = block.code[0].op else {
                panic!("missing undefined fallback")
            };
            assert_eq!(unit.constants[slot as usize], Constant::Undefined);
            assert_eq!(block.code[2].op, Op::JumpIfFalse(5));
            assert_eq!(block.code[4].op, Op::Jump(6));
            assert_eq!(
                block.code[6].op,
                Op::Apply {
                    operation: Operation::UpdateEmpty,
                    argc: 2
                }
            );
        }
    }

    #[test]
    fn reject_swapped_bound_declarations_but_allow_redeclarations() {
        for text in [
            "var x; var x; x;",
            "function f(x) {var x; return x;}",
            "function f(){} function f(){}",
        ] {
            check(script(text)).unwrap();
        }
        let mut unit = script("let x=1; {let x=2; x;}");
        let mut ids = unit
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.code)
            .filter_map(|ins| match &mut ins.op {
                Op::Apply {
                    operation: Operation::Deferred(Action::Bind(slot)),
                    ..
                } => Some(slot),
                _ => None,
            });
        let outer = ids.next().unwrap();
        let inner = ids.next().unwrap();
        assert_ne!(
            unit.names[*outer as usize].binding,
            unit.names[*inner as usize].binding
        );
        *outer = *inner;
        assert!(check(unit).is_err());
    }
}
