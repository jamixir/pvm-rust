#[cfg(test)]
mod tests {
    use pvm_core::core::{BitMask, Program, StartSet};
    use pvm_core::DecodeError;

    #[test]
    fn test_skip_basic_patterns() {
        let bitmask = BitMask::from_bytes(&[0b11], 1);
        let skip_distance = bitmask.skip(0);
        assert_eq!(skip_distance, 0);

        let bitmask = BitMask::from_bytes(&[0b1001], 3);
        assert_eq!(bitmask.skip(0), 2);

        let bitmask = BitMask::from_bytes(&[0b1, 0b1], 8);
        assert_eq!(bitmask.skip(0), 7);
    }

    #[test]
    fn test_skip_complex_instructions() {
        // Complex pattern: bit pattern 10010100 = 148
        // Bits 2, 4, 7 are set (positions 2, 4, 7 in little-endian)
        let bitmask = BitMask::from_bytes(&[0b0101_0001, 0b10], 9); // 0b10010100

        // From position 0, next instruction is at position 2 (skip 1)
        assert_eq!(bitmask.skip(0), 3);

        // From position 2, next instruction is at position 4 (skip 1)
        assert_eq!(bitmask.skip(4), 1);

        // From position 4, next instruction is at position 7 (skip 2)
        assert_eq!(bitmask.skip(6), 2);

        // From position 7, no more instructions
        assert_eq!(bitmask.skip(9), 0); // Trap instruction at position 10
    }

    #[test]
    fn test_skip_boundary_conditions() {
        // At end of bitmask - bit pattern: 10000000 = 128 (only bit 7 set)
        let bitmask = BitMask::from_bytes(&[0b10000000], 8); // 0b10000000, only bit 7 set
        assert_eq!(bitmask.skip(7), 0); // Next instruction is trap at position 8

        // Beyond bitmask length
        let bitmask = BitMask::from_bytes(&[0b1], 8); // 0b00000001
        assert_eq!(bitmask.skip(8), 0); // Trap instruction due to padding

        // Empty bitmask
        let bitmask = BitMask::from_bytes(&[], 0);
        assert_eq!(bitmask.skip(0), 0); // Trap instruction due to padding
    }

    #[test]
    fn test_build_start_set_simple_program() {
        // Program: [trap, fallthrough, store_imm_u8, imm1, imm2, trap]
        let program = Program::from_vec(vec![0x00, 0x01, 0x3E, 0x01, 0x05, 0x00]);
        let bitmask = BitMask::from_bytes(&[0b100111], program.len());

        let starts = StartSet::build(&program, &bitmask).unwrap();

        // Should have start at position 0 (always)
        assert!(starts.includes(0));

        // After trap (0x00), should mark next instruction as start
        assert!(starts.includes(1));

        // After fallthrough (0x01), should mark next instruction as start
        assert!(starts.includes(2));
    }

    #[test]
    fn test_build_start_set_with_jumps_and_branches() {
        // Program: [jump, imm1, imm2, branch_eq, imm1, imm2]
        let program = Program::from_vec(vec![0x28, 0x01, 0x05, 0xAA, 0x01, 0x0A]); // 0x28=40=jump, 0xAA=170=branch_eq
                                                                                   // Instructions at positions 0 and 3 (bits 0 and 3 set = 0b00001001 = 9)
        let bitmask = BitMask::from_bytes(&[9], program.len()); // 0b00001001

        let starts = StartSet::build(&program, &bitmask).unwrap();

        // Should have start at position 0 (always)
        assert!(starts.includes(0));

        // After jump, should mark next instruction as start
        assert!(starts.includes(3));

        // The end of the program is not a block start
        assert!(!starts.includes(6));
    }

    #[test]
    fn test_build_start_set_rejects_program_not_ending_in_termination() {
        // store_imm_u8 is not in T
        let program = Program::from_vec(vec![0x3E, 0x01, 0x05]);
        let bitmask = BitMask::from_bytes(&[1], program.len());
        assert_eq!(StartSet::build(&program, &bitmask).unwrap_err(), DecodeError::InvalidProgram);
    }

    #[test]
    fn test_build_start_set_rejects_unknown_opcode() {
        // opcode 3 is not in U
        let program = Program::from_vec(vec![0x03, 0x00]);
        let bitmask = BitMask::from_bytes(&[0b11], program.len());
        assert_eq!(StartSet::build(&program, &bitmask).unwrap_err(), DecodeError::InvalidProgram);
    }

    #[test]
    fn test_build_start_set_rejects_empty_program() {
        let program = Program::from_vec(vec![]);
        let bitmask = BitMask::from_bytes(&[], 0);
        assert_eq!(StartSet::build(&program, &bitmask).unwrap_err(), DecodeError::InvalidProgram);
    }

    #[test]
    fn test_build_start_set_multiple_termination_instructions() {
        // Program: [fallthrough, trap, jump, imm1, imm2]
        let program = Program::from_vec(vec![0x01, 0x00, 0x28, 0x01, 0x05]); // fallthrough, trap, jump
        let bitmask = BitMask::from_bytes(&[7], program.len()); // Bits 0, 1, 2 set = 0b00000111 = 7

        let starts = StartSet::build(&program, &bitmask).unwrap();

        // Should have start at position 0 (always)
        assert!(starts.includes(0));

        // After fallthrough at pos 0, should mark pos 1 as start
        assert!(starts.includes(1));

        // After trap at pos 1, should mark pos 2 as start
        assert!(starts.includes(2));
    }

    #[test]
    fn test_execute_panics_without_gas_when_entry_pc_is_not_an_instruction_start() {
        use pvm_core::vm::instructions::opcodes::MOVE_REG;
        use pvm_core::vm::test_builder::VmTestBuilder;
        use pvm_core::ExecutionResult;

        // move_reg at 0, its operand at 1, trap appended at 2
        for pc in [1, 3] {
            let mut vm = VmTestBuilder::new(vec![MOVE_REG, 0x10], &[0b1]).build();
            vm.state.pc = pc;
            assert!(matches!(vm.execute(), ExecutionResult::Panic));
            assert_eq!(vm.state.spent_gas, 0);
        }
    }
}
