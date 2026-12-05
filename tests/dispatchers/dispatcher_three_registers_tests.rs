#[cfg(test)]
mod tests {
    use pvm_core::core::Registers;
    use pvm_core::vm::dispatchers::three_registers::dispatch_three_registers;
    use pvm_core::vm::instructions::opcodes::*;
    use pvm_core::vm::test_builder::VmTestBuilder;
    use pvm_core::vm::InstructionResult;

    // r_i = i, except r9 = 0
    fn registers() -> Registers {
        let mut registers = Registers::new();
        (0..13).for_each(|i| registers.set(i, i as u64));
        registers.set(9, 0);
        registers
    }

    // r_A = r8, r_B = r9, r_D from byte2
    fn run(opcode: u8, byte2: u8) -> Registers {
        let mut vm = VmTestBuilder::new(vec![opcode, 0x98, byte2], &[0b1])
            .with_registers(registers())
            .build();
        assert_eq!(dispatch_three_registers(opcode, &mut vm), InstructionResult::Continue);
        vm.state.registers
    }

    #[test]
    fn destination_ignores_the_high_nibble() {
        // add_64 r7 = r8 + r9, written as 0x17
        let registers = run(ADD_64, 0x17);
        assert_eq!(registers.get(7), 8);
        assert_eq!(registers.get(12), 12);
    }

    #[test]
    fn destination_low_nibble_12_selects_r12() {
        let registers = run(ADD_64, 0x1C);
        assert_eq!(registers.get(12), 8);
    }

    #[test]
    fn destination_low_nibble_above_12_clamps_to_r12() {
        let registers = run(ADD_64, 0xFD);
        assert_eq!(registers.get(12), 8);
        assert_eq!(registers.get(7), 7);
    }

    #[test]
    fn cmov_moves_into_the_masked_destination() {
        // cmov_iz r7 = r8 if r9 == 0, written as 0x17
        let registers = run(CMOV_IZ, 0x17);
        assert_eq!(registers.get(7), 8);
        assert_eq!(registers.get(12), 12);
    }
}
