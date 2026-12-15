//! Stack-depth and control-flow verifier for Boacam bytecode.
//!
//! A code block is checked before it runs. The check visits each
//! instruction once, because each program point has exactly one stack
//! depth. Loops are allowed when every path reaches the loop head with the
//! same depth.

use super::bytecode::{Instruction, Op};
use std::ops::Range;

/// The largest stack depth that a code block may reach.
const MAX_STACK_DEPTH: u32 = 65_536;

/// Why a code block fails verification. `pc` is an instruction index in the
/// block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowError {
    /// The block has no instructions.
    Empty,
    /// The span is inverted, or it ends after the source.
    Span {
        pc: usize,
        span: Range<u32>,
        source_len: u32,
    },
    /// A `Constant` operand is not an index into the constant table.
    ConstantIndex { pc: usize, index: u32, count: usize },
    /// A `Resolve` or `Store` operand is not an index into the name table.
    NameIndex { pc: usize, index: u32, count: usize },
    /// A `Closure`, `Forward` or `Eval` operand is not an index into the block table.
    BlockIndex { pc: usize, index: u32, count: usize },
    /// An `Apply` names an argument count that its operation does not accept.
    Arity { pc: usize, argc: u32 },
    /// A jump target is not an instruction of this block.
    JumpTarget { pc: usize, target: u32, len: usize },
    /// The instruction needs `needed` values, but the stack holds `found`.
    Underflow { pc: usize, needed: u32, found: u32 },
    /// `Return` or `Throw` needs exactly one value, but the stack holds
    /// `found`.
    Terminator { pc: usize, found: u32 },
    /// Two paths reach `pc` with different depths. `from` is the instruction
    /// of the path that brought the depth `found`. `expected` is the depth
    /// of the earlier path.
    StackMismatch {
        pc: usize,
        from: usize,
        expected: u32,
        found: u32,
    },
    /// The instruction at `pc` would raise the depth to `depth`, which is
    /// above the cap.
    StackLimit { pc: usize, depth: u32 },
    /// The instruction at `pc` falls through past the last instruction.
    FallOff { pc: usize },
    /// No path from the first instruction reaches `pc`.
    Unreachable { pc: usize },
}

/// Verify one code block. On success, return the peak stack depth.
///
/// `source_len` is the source length in UTF-16 code units. `constants`,
/// `names` and `blocks` are the table sizes that the operands index.
pub(super) fn verify_flow(
    code: &[Instruction],
    source_len: u32,
    constants: usize,
    names: usize,
    blocks: usize,
) -> Result<u32, FlowError> {
    if code.is_empty() {
        return Err(FlowError::Empty);
    }
    let len = code.len();
    // Check every static operand first, so that a bad operand is reported
    // before any flow error, whether or not the instruction is reachable.
    for (pc, instruction) in code.iter().enumerate() {
        check_operands(pc, instruction, len, source_len, constants, names, blocks)?;
    }
    flow(code)
}

/// Checks that depend on one instruction only: span, operand indexes,
/// arity and jump targets.
fn check_operands(
    pc: usize,
    instruction: &Instruction,
    len: usize,
    source_len: u32,
    constants: usize,
    names: usize,
    blocks: usize,
) -> Result<(), FlowError> {
    let span = &instruction.span;
    if span.start > span.end || span.end > source_len {
        return Err(FlowError::Span {
            pc,
            span: span.clone(),
            source_len,
        });
    }
    match &instruction.op {
        Op::Constant(index) => {
            if (*index as usize) >= constants {
                return Err(FlowError::ConstantIndex {
                    pc,
                    index: *index,
                    count: constants,
                });
            }
        }
        Op::Resolve(index) | Op::Store(index) => {
            if (*index as usize) >= names {
                return Err(FlowError::NameIndex {
                    pc,
                    index: *index,
                    count: names,
                });
            }
        }
        Op::Closure(index) | Op::Eval(index) | Op::Forward(index) => {
            if (*index as usize) >= blocks {
                return Err(FlowError::BlockIndex {
                    pc,
                    index: *index,
                    count: blocks,
                });
            }
        }
        Op::Apply { operation, argc } => {
            if !operation.valid_arity(*argc) {
                return Err(FlowError::Arity { pc, argc: *argc });
            }
        }
        Op::Jump(target)
        | Op::JumpIfFalse(target)
        | Op::JumpIfTrue(target)
        | Op::JumpIfNotNullish(target) => {
            if (*target as usize) >= len {
                return Err(FlowError::JumpTarget {
                    pc,
                    target: *target,
                    len,
                });
            }
        }
        Op::Pop | Op::Dup | Op::Return | Op::Throw => {}
    }
    Ok(())
}

/// What happens after an instruction runs. `depth` is the stack depth that
/// the successor sees.
enum Exit {
    /// `Return` or `Throw`: no successor.
    Stop,
    /// Fall through to the next instruction.
    Fall(u32),
    /// Unconditional jump to the target.
    Jump(usize, u32),
    /// Conditional jump: the target or the next instruction, both at the
    /// same depth.
    Branch(usize, u32),
}

/// The stack effect of one instruction at entry depth `depth`. Fails when
/// the stack does not hold the values that the instruction needs.
fn exit(pc: usize, op: &Op, depth: u32) -> Result<Exit, FlowError> {
    let need = |needed: u32| {
        if depth < needed {
            Err(FlowError::Underflow {
                pc,
                needed,
                found: depth,
            })
        } else {
            Ok(())
        }
    };
    match op {
        Op::Constant(_) | Op::Resolve(_) | Op::Closure(_) | Op::Eval(_) | Op::Forward(_) => {
            Ok(Exit::Fall(depth + 1))
        }
        Op::Store(_) => {
            need(1)?;
            Ok(Exit::Fall(depth))
        }
        Op::Apply { argc, .. } => {
            need(*argc)?;
            Ok(Exit::Fall(depth - *argc + 1))
        }
        Op::Pop => {
            need(1)?;
            Ok(Exit::Fall(depth - 1))
        }
        Op::Dup => {
            need(1)?;
            Ok(Exit::Fall(depth + 1))
        }
        Op::Jump(target) => Ok(Exit::Jump(*target as usize, depth)),
        Op::JumpIfFalse(target) | Op::JumpIfTrue(target) | Op::JumpIfNotNullish(target) => {
            need(1)?;
            Ok(Exit::Branch(*target as usize, depth - 1))
        }
        Op::Return | Op::Throw => {
            if depth == 1 {
                Ok(Exit::Stop)
            } else {
                Err(FlowError::Terminator { pc, found: depth })
            }
        }
    }
}

/// Walk the control-flow graph from the first instruction. Each instruction
/// is queued once, when its entry depth is first set. Any later arrival must
/// bring the same depth, so the walk takes linear time and loops are allowed.
fn flow(code: &[Instruction]) -> Result<u32, FlowError> {
    let len = code.len();
    let mut entry: Vec<Option<u32>> = vec![None; len];
    let mut work = vec![0usize];
    entry[0] = Some(0);
    while let Some(pc) = work.pop() {
        let depth = entry[pc].ok_or(FlowError::Unreachable { pc })?;
        match exit(pc, &code[pc].op, depth)? {
            Exit::Stop => {}
            Exit::Jump(target, next) => reach(&mut entry, &mut work, pc, target, next)?,
            Exit::Fall(next) => fall(&mut entry, &mut work, pc, len, next)?,
            Exit::Branch(target, next) => {
                reach(&mut entry, &mut work, pc, target, next)?;
                fall(&mut entry, &mut work, pc, len, next)?;
            }
        }
    }
    if let Some(pc) = entry.iter().position(Option::is_none) {
        return Err(FlowError::Unreachable { pc });
    }
    Ok(entry.iter().flatten().copied().max().unwrap_or(0))
}

/// Record that `to` is reached from `from` at `depth`. Fail when the depth is
/// above the cap, or when `to` has another depth already.
fn reach(
    entry: &mut [Option<u32>],
    work: &mut Vec<usize>,
    from: usize,
    to: usize,
    depth: u32,
) -> Result<(), FlowError> {
    if depth > MAX_STACK_DEPTH {
        return Err(FlowError::StackLimit { pc: from, depth });
    }
    match entry[to] {
        None => {
            entry[to] = Some(depth);
            work.push(to);
            Ok(())
        }
        Some(expected) if expected == depth => Ok(()),
        Some(expected) => Err(FlowError::StackMismatch {
            pc: to,
            from,
            expected,
            found: depth,
        }),
    }
}

/// Fall through from `pc` to the next instruction. The block must not end
/// there.
fn fall(
    entry: &mut [Option<u32>],
    work: &mut Vec<usize>,
    pc: usize,
    len: usize,
    depth: u32,
) -> Result<(), FlowError> {
    if pc + 1 == len {
        return Err(FlowError::FallOff { pc });
    }
    reach(entry, work, pc, pc + 1, depth)
}

#[cfg(test)]
mod tests {
    use super::super::bytecode::{Instruction, Op, Operation};
    use super::{FlowError, verify_flow};

    const SOURCE_LEN: u32 = 16;

    fn ins(op: Op) -> Instruction {
        Instruction { op, span: 0..1 }
    }

    /// Verify with four constants, four names and four blocks.
    fn check(ops: Vec<Op>) -> Result<u32, FlowError> {
        let code: Vec<Instruction> = ops.into_iter().map(ins).collect();
        verify_flow(&code, SOURCE_LEN, 4, 4, 4)
    }

    fn add() -> Op {
        Op::Apply {
            operation: Operation::Add,
            argc: 2,
        }
    }

    #[test]
    fn empty_block_is_rejected() {
        assert_eq!(verify_flow(&[], SOURCE_LEN, 4, 4, 4), Err(FlowError::Empty));
    }

    #[test]
    fn straight_line_peak_is_the_largest_depth() {
        assert_eq!(
            check(vec![Op::Constant(0), Op::Constant(1), add(), Op::Return]),
            Ok(2)
        );
    }

    #[test]
    fn return_and_throw_need_exactly_one_value() {
        assert_eq!(
            check(vec![Op::Constant(0), Op::Constant(1), Op::Return]),
            Err(FlowError::Terminator { pc: 2, found: 2 })
        );
        assert_eq!(
            check(vec![Op::Return]),
            Err(FlowError::Terminator { pc: 0, found: 0 })
        );
        assert_eq!(check(vec![Op::Constant(0), Op::Throw]), Ok(1));
    }

    #[test]
    fn apply_pops_its_arguments() {
        assert_eq!(
            check(vec![Op::Constant(0), add(), Op::Return]),
            Err(FlowError::Underflow {
                pc: 1,
                needed: 2,
                found: 1
            })
        );
    }

    #[test]
    fn apply_arity_is_checked_before_flow() {
        let ops = vec![
            Op::Constant(0),
            Op::Constant(0),
            Op::Constant(0),
            Op::Apply {
                operation: Operation::Add,
                argc: 3,
            },
            Op::Return,
        ];
        assert_eq!(check(ops), Err(FlowError::Arity { pc: 3, argc: 3 }));
    }

    #[test]
    fn store_checks_and_keeps_its_value() {
        assert_eq!(
            check(vec![Op::Constant(0), Op::Store(0), Op::Return]),
            Ok(1)
        );
        assert_eq!(
            check(vec![Op::Store(0), Op::Return]),
            Err(FlowError::Underflow {
                pc: 0,
                needed: 1,
                found: 0
            })
        );
    }

    #[test]
    fn resolve_closure_and_eval_push_one_value_each() {
        let ops = vec![
            Op::Resolve(0),
            Op::Closure(0),
            add(),
            Op::Eval(0),
            add(),
            Op::Return,
        ];
        assert_eq!(check(ops), Ok(2));
    }

    #[test]
    fn dup_pushes_one_more_and_pop_removes_one() {
        assert_eq!(
            check(vec![Op::Constant(0), Op::Dup, add(), Op::Return]),
            Ok(2)
        );
        assert_eq!(
            check(vec![Op::Pop]),
            Err(FlowError::Underflow {
                pc: 0,
                needed: 1,
                found: 0
            })
        );
        assert_eq!(
            check(vec![Op::Dup]),
            Err(FlowError::Underflow {
                pc: 0,
                needed: 1,
                found: 0
            })
        );
        assert_eq!(
            check(vec![Op::Constant(0), Op::Pop, Op::Constant(1), Op::Return]),
            Ok(1)
        );
    }

    #[test]
    fn operand_indexes_are_checked() {
        assert_eq!(check(vec![Op::Constant(3), Op::Return]), Ok(1));
        assert_eq!(
            check(vec![Op::Constant(4)]),
            Err(FlowError::ConstantIndex {
                pc: 0,
                index: 4,
                count: 4
            })
        );
        assert_eq!(
            check(vec![Op::Resolve(4)]),
            Err(FlowError::NameIndex {
                pc: 0,
                index: 4,
                count: 4
            })
        );
        assert_eq!(
            check(vec![Op::Store(4)]),
            Err(FlowError::NameIndex {
                pc: 0,
                index: 4,
                count: 4
            })
        );
        assert_eq!(
            check(vec![Op::Closure(4)]),
            Err(FlowError::BlockIndex {
                pc: 0,
                index: 4,
                count: 4
            })
        );
        assert_eq!(
            check(vec![Op::Eval(4)]),
            Err(FlowError::BlockIndex {
                pc: 0,
                index: 4,
                count: 4
            })
        );
    }

    #[test]
    fn spans_must_lie_in_the_source() {
        let outside = vec![Instruction {
            op: Op::Constant(0),
            span: 5..11,
        }];
        assert_eq!(
            verify_flow(&outside, 10, 4, 4, 4),
            Err(FlowError::Span {
                pc: 0,
                span: 5..11,
                source_len: 10
            })
        );
        let inverted = vec![Instruction {
            op: Op::Constant(0),
            span: std::ops::Range { start: 3, end: 2 },
        }];
        assert_eq!(
            verify_flow(&inverted, 10, 4, 4, 4),
            Err(FlowError::Span {
                pc: 0,
                span: std::ops::Range { start: 3, end: 2 },
                source_len: 10
            })
        );
        let at_end = vec![
            Instruction {
                op: Op::Constant(0),
                span: 10..10,
            },
            Instruction {
                op: Op::Return,
                span: 0..0,
            },
        ];
        assert_eq!(verify_flow(&at_end, 10, 4, 4, 4), Ok(1));
    }

    #[test]
    fn jump_targets_must_be_instructions() {
        assert_eq!(
            check(vec![Op::Jump(2), Op::Return]),
            Err(FlowError::JumpTarget {
                pc: 0,
                target: 2,
                len: 2
            })
        );
        assert_eq!(
            check(vec![Op::Constant(0), Op::JumpIfFalse(9), Op::Return]),
            Err(FlowError::JumpTarget {
                pc: 1,
                target: 9,
                len: 3
            })
        );
    }

    #[test]
    fn falling_off_the_end_is_rejected() {
        assert_eq!(
            check(vec![Op::Constant(0)]),
            Err(FlowError::FallOff { pc: 0 })
        );
        assert_eq!(
            check(vec![Op::Constant(0), Op::JumpIfFalse(0)]),
            Err(FlowError::FallOff { pc: 1 })
        );
    }

    #[test]
    fn unreachable_instructions_are_rejected() {
        assert_eq!(
            check(vec![
                Op::Constant(0),
                Op::Jump(3),
                Op::Constant(1),
                Op::Return
            ]),
            Err(FlowError::Unreachable { pc: 2 })
        );
    }

    #[test]
    fn conditional_jumps_pop_their_condition() {
        assert_eq!(
            check(vec![Op::JumpIfFalse(0)]),
            Err(FlowError::Underflow {
                pc: 0,
                needed: 1,
                found: 0
            })
        );
        // Both successors of JumpIfNotNullish see depth 0.
        assert_eq!(
            check(vec![
                Op::Constant(0),
                Op::JumpIfNotNullish(3),
                Op::Jump(3),
                Op::Constant(0),
                Op::Return
            ]),
            Ok(1)
        );
    }

    #[test]
    fn branches_that_merge_must_agree_on_depth() {
        // Path through 2 and 3 arrives at 5 with depth 1. Path through 4
        // arrives with depth 0.
        let ops = vec![
            Op::Constant(0),
            Op::JumpIfFalse(4),
            Op::Constant(0),
            Op::Jump(5),
            Op::Jump(5),
            Op::Return,
        ];
        assert!(matches!(
            check(ops),
            Err(FlowError::StackMismatch { pc: 5, .. })
        ));
    }

    #[test]
    fn loops_with_balanced_stack_are_allowed() {
        assert_eq!(
            check(vec![
                Op::Constant(0),
                Op::JumpIfTrue(0),
                Op::Constant(0),
                Op::Return
            ]),
            Ok(1)
        );
    }

    #[test]
    fn loops_that_grow_the_stack_are_rejected() {
        assert_eq!(
            check(vec![Op::Constant(0), Op::Dup, Op::JumpIfTrue(0)]),
            Err(FlowError::StackMismatch {
                pc: 0,
                from: 2,
                expected: 0,
                found: 1
            })
        );
    }

    #[test]
    fn stack_depth_is_capped_at_65536() {
        let mut at_cap = vec![Op::Constant(0); 65_536];
        at_cap.extend(vec![Op::Pop; 65_535]);
        at_cap.push(Op::Return);
        assert_eq!(check(at_cap), Ok(65_536));

        let mut over_cap = vec![Op::Constant(0); 65_537];
        over_cap.push(Op::Return);
        assert_eq!(
            check(over_cap),
            Err(FlowError::StackLimit {
                pc: 65_536,
                depth: 65_537
            })
        );
    }
}
