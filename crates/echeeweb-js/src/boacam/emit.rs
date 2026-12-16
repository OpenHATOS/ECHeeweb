//! Iterative lowering. The semantic node table provides parent-before-child
//! order, so neither code generation nor verification needs a recursive walk.
use super::{Error, Goal, Program, Source, Span, bytecode::*};
use oxc_ast::{
    AstKind as K,
    ast::{BinaryOperator, LogicalOperator, UnaryOperator},
};
use oxc_index::Idx;
use oxc_semantic::AstNodes;
use oxc_span::{GetSpan, Span as ByteSpan};
use std::collections::HashMap;

const MAX_BLOCKS: usize = 524_288;
const MAX_INSTRUCTIONS: usize = 2_097_152;
const MAX_DEPTH: usize = 512;

#[derive(Default)]
struct Pools {
    names: Vec<Name>,
    constants: Vec<Constant>,
}

impl Pools {
    fn name(&mut self, spelling: &str, binding: Option<usize>) -> u32 {
        let slot = self.names.len() as u32;
        self.names.push(Name {
            spelling: spelling.to_owned(),
            binding,
        });
        slot
    }
    fn constant(&mut self, value: Constant) -> Op {
        let slot = self.constants.len() as u32;
        self.constants.push(value);
        Op::Constant(slot)
    }
}

pub(super) fn emit(
    source: &Source,
    goal: Goal,
    program: Program,
    nodes: &AstNodes<'_>,
    span: &dyn Fn(ByteSpan) -> Result<Span, Error>,
) -> Result<Bytecode, Error> {
    let limit = |resource, offset| Error::Limit {
        resource,
        at: source.unit_location(offset).expect("mapped source offset"),
    };
    if nodes.len() > MAX_BLOCKS {
        return Err(limit("bytecode blocks", 0));
    }
    let mut children = vec![Vec::new(); nodes.len()];
    let mut depths = vec![0; nodes.len()];
    for (id, node) in nodes.iter_enumerated().skip(1) {
        let parent = nodes.parent_id(id).index();
        let i = id.index();
        if parent >= i {
            return Err(Error::Internal("non-forward node"));
        }
        depths[i] = depths[parent] + 1;
        if depths[i] > MAX_DEPTH {
            return Err(limit("bytecode nesting", span(node.kind().span())?.start));
        }
        children[parent].push(i as u32);
    }
    let refs: HashMap<_, _> = program
        .references
        .iter()
        .map(|r| (r.span.start, r.binding))
        .collect();
    let mut pools = Pools::default();
    let mut blocks = Vec::with_capacity(nodes.len());
    let mut total = 0;
    for (id, node) in nodes.iter_enumerated() {
        let kind = node.kind();
        let range = span(kind.span())?;
        let scope = node.scope_id().index();
        let args = &children[id.index()];
        let raw = || source.units()[range.start as usize..range.end as usize].to_vec();
        let mut code = Vec::with_capacity(args.len() + 3);
        let mut put = |op| {
            code.push(Instruction {
                op,
                span: range.clone(),
            })
        };
        let apply = |operation, argc| Op::Apply { operation, argc };
        let mut throw = false;
        match kind {
            K::NumericLiteral(x) => put(pools.constant(Constant::Number(x.value))),
            K::BooleanLiteral(x) => put(pools.constant(Constant::Boolean(x.value))),
            K::NullLiteral(_) => put(pools.constant(Constant::Null)),
            K::StringLiteral(_) => put(pools.constant(Constant::String(raw()))),
            K::BigIntLiteral(_) => put(pools.constant(Constant::BigInt(raw()))),
            K::RegExpLiteral(_) => {
                let literal = raw();
                if let Some(end) = literal.iter().rposition(|&c| c == 47)
                    && literal[end + 1..].iter().any(|c| matches!(c, 117 | 118))
                    && super::buffer_boundary_escape(&literal[..end])
                {
                    return Err(Error::Syntax {
                        at: source.unit_location(range.start),
                        message: "Invalid Unicode regular expression escape".into(),
                    });
                }
                put(pools.constant(Constant::RegExp(literal)));
            }
            K::TemplateElement(x) => put(pools.constant(Constant::Template {
                raw: raw(),
                valid: x.value.cooked.is_some(),
            })),
            K::IdentifierName(x) => put(pools.constant(Constant::Property(x.name.to_string()))),
            K::LabelIdentifier(x) => put(pools.constant(Constant::Label(x.name.to_string()))),
            K::PrivateIdentifier(x) => put(pools.constant(Constant::Private(x.name.to_string()))),
            K::IdentifierReference(x) => {
                let binding = *refs
                    .get(&range.start)
                    .ok_or(Error::Internal("missing name"))?;
                put(Op::Resolve(pools.name(x.name.as_str(), binding)));
            }
            K::ThisExpression(_) => put(apply(Operation::This, 0)),
            K::Super(_) => put(apply(Operation::Super, 0)),
            K::ImportMeta(_) => put(apply(Operation::ImportMeta, 0)),
            K::NewTarget(_) => put(apply(Operation::NewTarget, 0)),
            K::EmptyStatement(_) | K::Hashbang(_) => put(pools.constant(Constant::Empty)),
            K::Program(_) => {
                put(pools.constant(Constant::Undefined));
                for &child in args {
                    put(Op::Eval(child));
                    put(apply(Operation::UpdateEmpty, 2));
                }
            }
            K::ParenthesizedExpression(_) => {
                let &[child] = args.as_slice() else {
                    return Err(Error::Internal("parenthesized operand"));
                };
                put(Op::Forward(child));
            }
            K::TemplateLiteral(x) => {
                // Oxc visits the literal elements before the expressions.
                // Interleave them in the order required by the operation.
                if args.len() != 2 * x.expressions.len() + 1
                    || x.quasis.len() != x.expressions.len() + 1
                {
                    return Err(Error::Internal("template operands"));
                }
                let (parts, values) = args.split_at(x.quasis.len());
                for (i, &part) in parts.iter().enumerate() {
                    put(Op::Closure(part));
                    if let Some(&value) = values.get(i) {
                        put(Op::Closure(value));
                    }
                }
                put(apply(
                    Operation::Deferred(Action::Template),
                    args.len() as u32,
                ));
            }
            K::SequenceExpression(_) | K::ExpressionStatement(_) | K::Directive(_) => {
                if args.is_empty() {
                    put(pools.constant(Constant::Undefined));
                }
                for (i, &child) in args.iter().enumerate() {
                    if i != 0 {
                        put(Op::Pop);
                    }
                    put(Op::Eval(child));
                }
            }
            K::ReturnStatement(_) | K::ThrowStatement(_) => {
                if let Some(&child) = args.first() {
                    put(Op::Eval(child));
                } else {
                    put(pools.constant(Constant::Undefined));
                }
                if matches!(kind, K::ThrowStatement(_)) {
                    throw = true;
                } else {
                    put(apply(Operation::FunctionReturn, 1));
                }
            }
            K::BinaryExpression(x) => {
                let &[left, right] = args.as_slice() else {
                    return Err(Error::Internal("binary operands"));
                };
                put(Op::Eval(left));
                put(Op::Eval(right));
                put(apply(
                    if x.operator == BinaryOperator::Addition {
                        Operation::Add
                    } else {
                        Operation::Binary(x.operator)
                    },
                    2,
                ));
            }
            K::UnaryExpression(x)
                if !matches!(x.operator, UnaryOperator::Typeof | UnaryOperator::Delete) =>
            {
                let &[value] = args.as_slice() else {
                    return Err(Error::Internal("unary operand"));
                };
                put(Op::Eval(value));
                put(apply(Operation::Unary(x.operator), 1));
            }
            K::LogicalExpression(x) => {
                let &[left, right] = args.as_slice() else {
                    return Err(Error::Internal("logical operands"));
                };
                put(Op::Eval(left));
                put(Op::Dup);
                put(match x.operator {
                    LogicalOperator::Or => Op::JumpIfTrue(5),
                    LogicalOperator::And => Op::JumpIfFalse(5),
                    LogicalOperator::Coalesce => Op::JumpIfNotNullish(5),
                });
                put(Op::Pop);
                put(Op::Eval(right));
            }
            K::IfStatement(_) => {
                let &[test, yes, ref no @ ..] = args.as_slice() else {
                    return Err(Error::Internal("if operands"));
                };
                // Both arms converge at UpdateEmpty. A selected empty
                // statement yields undefined, not a previous script value.
                put(pools.constant(Constant::Undefined));
                put(Op::Eval(test));
                put(Op::JumpIfFalse(5));
                put(Op::Eval(yes));
                put(Op::Jump(6));
                if let Some(&other) = no.first() {
                    put(Op::Eval(other));
                } else {
                    put(pools.constant(Constant::Undefined));
                }
                put(apply(Operation::UpdateEmpty, 2));
            }
            K::ConditionalExpression(_) => {
                let &[test, yes, no] = args.as_slice() else {
                    return Err(Error::Internal("conditional operands"));
                };
                put(Op::Eval(test));
                put(Op::JumpIfFalse(4));
                put(Op::Eval(yes));
                put(Op::Jump(5));
                put(Op::Eval(no));
            }
            K::StaticMemberExpression(_) if program.legacy_call_targets.contains(&range) => {
                // The synthetic property is never read. Consume its block
                // as metadata only, then evaluate the call and fail.
                let &[call, property] = args.as_slice() else {
                    return Err(Error::Internal("legacy target"));
                };
                put(Op::Eval(property));
                put(Op::Pop);
                put(Op::Eval(call));
                put(apply(Operation::ReferenceError, 1));
            }
            _ => {
                let action = deferred(kind, &mut pools)?;
                for &child in args {
                    put(Op::Closure(child));
                }
                put(apply(Operation::Deferred(action), args.len() as u32));
            }
        }
        put(if throw { Op::Throw } else { Op::Return });
        total += code.len();
        if total > MAX_INSTRUCTIONS {
            return Err(limit("bytecode work", range.start));
        }
        blocks.push(Block {
            scope,
            code,
            peak: 0,
        });
    }
    Bytecode::checked(
        goal,
        program,
        pools.constants,
        pools.names,
        blocks,
        source.units().into(),
    )
    .map_err(Error::Verification)
}

fn deferred(kind: K<'_>, pools: &mut Pools) -> Result<Action, Error> {
    use Action::*;
    Ok(match kind {
        K::BindingIdentifier(x) => {
            Bind(pools.name(x.name.as_str(), x.symbol_id.get().map(Idx::index)))
        }
        K::ArrayExpression(_) => Array,
        K::Elision(_) => Hole,
        K::ObjectExpression(_) => Object,
        K::ObjectProperty(x) => Property {
            computed: x.key.is_computed(),
            shorthand: x.shorthand,
        },
        K::ObjectMethodProperty(x) => ObjectMethod {
            computed: x.key.is_computed(),
            kind: x.kind,
        },
        K::TaggedTemplateExpression(_) => Tag,
        K::ComputedMemberExpression(x) => Member {
            optional: x.optional,
            computed: true,
            private: false,
        },
        K::StaticMemberExpression(x) => Member {
            optional: x.optional,
            computed: false,
            private: false,
        },
        K::PrivateFieldExpression(x) => Member {
            optional: x.optional,
            computed: false,
            private: true,
        },
        K::CallExpression(x) => Call {
            optional: x.optional,
        },
        K::NewExpression(_) => Construct,
        K::SpreadElement(_) => Spread,
        K::UpdateExpression(x) => Update {
            operator: x.operator,
            prefix: x.prefix,
        },
        K::UnaryExpression(x) => UnaryReference(x.operator),
        K::PrivateInExpression(_) => PrivateIn,
        K::AssignmentExpression(x) => Assign(x.operator),
        K::ArrayAssignmentTarget(_) => ArrayTarget,
        K::ObjectAssignmentTarget(_) => ObjectTarget,
        K::AssignmentTargetRest(_) => RestTarget,
        K::AssignmentTargetWithDefault(_) => DefaultTarget,
        K::AssignmentTargetPropertyIdentifier(_) => ShorthandTarget,
        K::AssignmentTargetPropertyProperty(x) => PropertyTarget {
            computed: x.name.is_computed(),
        },
        K::AwaitExpression(_) => Await,
        K::ChainExpression(_) => Chain,
        K::BlockStatement(_) => Block,
        K::VariableDeclaration(x) => Declare(x.kind),
        K::VariableDeclarator(_) => Declarator,
        K::DoWhileStatement(_) => DoWhile,
        K::WhileStatement(_) => While,
        K::ForStatement(x) => For {
            init: x.init.is_some(),
            test: x.test.is_some(),
            update: x.update.is_some(),
        },
        K::ForInStatement(_) => ForIn,
        K::ForOfStatement(x) => ForOf {
            asynchronous: x.r#await,
        },
        K::ContinueStatement(_) => Continue,
        K::BreakStatement(_) => Break,
        K::WithStatement(_) => With,
        K::SwitchStatement(_) => Switch,
        K::SwitchCase(x) => Case {
            test: x.test.is_some(),
        },
        K::LabeledStatement(_) => Label,
        K::TryStatement(x) => Try {
            catch: x.handler.is_some(),
            finally: x.finalizer.is_some(),
        },
        K::CatchClause(_) => Catch,
        K::CatchParameter(_) => CatchParameter,
        K::DebuggerStatement(_) => Debugger,
        K::AssignmentPattern(_) => DefaultBinding,
        K::ObjectPattern(_) => ObjectPattern,
        K::BindingProperty(x) => BindingProperty {
            computed: x.key.is_computed(),
            shorthand: x.shorthand,
        },
        K::ArrayPattern(_) => ArrayPattern,
        K::BindingRestElement(_) => RestBinding,
        K::Function(x) => Function {
            declaration: x.is_declaration(),
            generator: x.generator,
            asynchronous: x.r#async,
        },
        K::FormalParameters(_) => Parameters,
        K::FormalParameter(_) => Parameter,
        K::FormalParameterRest(_) => RestParameter,
        K::FunctionBody(_) => FunctionBody,
        K::ArrowFunctionExpression(x) => Arrow {
            asynchronous: x.r#async,
            expression: x.is_expression(),
        },
        K::YieldExpression(x) => Yield {
            delegate: x.delegate,
        },
        K::Class(x) => Class {
            declaration: !x.is_expression(),
            named: x.id.is_some(),
            extends: x.heritage.is_some(),
        },
        K::ClassBody(_) => ClassBody,
        K::MethodDefinition(x) => Method {
            kind: x.kind,
            computed: x.key.is_computed(),
            is_static: x.r#static,
        },
        K::PropertyDefinition(x) => Field {
            computed: x.key.is_computed(),
            is_static: x.r#static,
        },
        K::StaticBlock(_) => StaticBlock,
        K::AccessorProperty(x) => Accessor {
            computed: x.key.is_computed(),
            is_static: x.r#static,
        },
        K::Decorator(_) => Decorator,
        K::ImportExpression(x) => DynamicImport(x.phase),
        K::ImportDeclaration(x) => Import(x.phase),
        K::ImportSpecifier(_) => ImportName,
        K::ImportDefaultSpecifier(_) => ImportDefault,
        K::ImportNamespaceSpecifier(_) => ImportNamespace,
        K::WithClause(_) => Attributes,
        K::ImportAttribute(_) => Attribute,
        K::ExportDeclaration(_) => Export,
        K::ExportNamedDeclaration(_) => ExportNames,
        K::ExportFromDeclaration(_) => ExportFrom,
        K::ExportDefaultDeclaration(_) => ExportDefault,
        K::ExportAllDeclaration(_) => ExportAll,
        K::ExportSpecifier(_) => ExportName,
        _ => return Err(Error::Internal("unsupported syntax in bytecode")),
    })
}
