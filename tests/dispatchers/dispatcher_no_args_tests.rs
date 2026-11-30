#[cfg(test)]
mod tests {
    use pvm_core::core::{BitMask, Program, Registers};
    use pvm_core::vm::dispatchers::no_args::dispatch_no_args;
    use pvm_core::vm::instructions::opcodes::*;
    use pvm_core::vm::{InstructionResult, VmContext, VmState};

    #[test]
    fn test_all_no_args_opcodes() {
        // fallthrough at 0, trap at 1
        let context = VmContext::new(Program::from_vec(vec![FALLTHROUGH, TRAP]), BitMask::from_bytes(&[0b11], 2), vec![], None).unwrap();
        let state = VmState::new(Registers::new(), 0, 1000);
        let dispatch = |opcode| dispatch_no_args(opcode, &context, &state);
        assert_eq!(dispatch(TRAP), InstructionResult::Panic);
        assert_eq!(dispatch(FALLTHROUGH), InstructionResult::Jump(1));
        assert_eq!(dispatch(UNLIKELY), InstructionResult::Continue);
        assert!(!pvm_core::core::consts::is_termination_instruction(UNLIKELY));
        assert_eq!(dispatch(ECALLI), InstructionResult::Panic);
    }
}
