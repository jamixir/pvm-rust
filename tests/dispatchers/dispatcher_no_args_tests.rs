#[cfg(test)]
mod tests {
    use pvm_core::vm::dispatchers::no_args::dispatch_no_args;
    use pvm_core::vm::instructions::opcodes::*;
    use pvm_core::vm::InstructionResult;

    #[test]
    fn test_all_no_args_opcodes() {
        assert_eq!(dispatch_no_args(TRAP), InstructionResult::Panic);
        assert_eq!(dispatch_no_args(FALLTHROUGH), InstructionResult::Continue);
        assert_eq!(dispatch_no_args(UNLIKELY), InstructionResult::Continue);
        assert!(!pvm_core::core::consts::is_termination_instruction(UNLIKELY));
        assert_eq!(dispatch_no_args(ECALLI), InstructionResult::Panic);
    }
}
