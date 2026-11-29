use crate::vm::instructions::opcodes::*;
use crate::vm::{InstructionResult, Vm, VmContext, VmState};

#[inline(always)]
pub fn dispatch_no_args(opcode: u8, context: &VmContext, state: &VmState) -> InstructionResult {
    match opcode {
        TRAP => InstructionResult::Panic,
        // Formula (A.20) v0.8.0: fallthrough is a static jump to the next instruction
        FALLTHROUGH => context.static_jump(context.bitmask.next_instruction(state.pc)),
        UNLIKELY => InstructionResult::Continue,
        _ => InstructionResult::Panic,
    }
}

impl Vm {
    #[inline(always)]
    pub fn dispatch_no_args(&self, opcode: u8) -> InstructionResult {
        dispatch_no_args(opcode, &self.context, &self.state)
    }
}
