// GP v0.8.0 (A.20), (A.21): jump and branch targets must start a basic block
use pvm_core::core::{BitMask, Program, Registers};
use pvm_core::vm::instructions::opcodes::{BRANCH_EQ_IMM, ECALLI, FALLTHROUGH};
use pvm_core::vm::test_builder::VmTestBuilder;
use pvm_core::vm::{Vm, VmContext, VmState};
use pvm_core::{ExecutionResult, StepResult};
use std::sync::Arc;

// No trap appended, so the last instruction really is last
fn vm_without_trap(code: Vec<u8>, bitmask: &[u8]) -> Vm {
    let len = code.len();
    let context = VmContext::new(Program::from_vec(code), BitMask::from_bytes(bitmask, len), vec![], None).unwrap();
    Vm::new(Arc::new(context), VmState::new(Registers::new(), 0, 1000), None)
}

// branch_eq_imm r0 == 1 (not taken, r0 is 0) at 0; ecalli 0 at 4; trap at 6 (plus the appended trap)
fn untaken_branch_to(target: u8) -> Vm {
    VmTestBuilder::new(vec![BRANCH_EQ_IMM, 0x10, 1, target, ECALLI, 0, 0], &[0b0101_0001]).build()
}

#[test]
fn untaken_branch_to_a_block_start_falls_through() {
    assert!(matches!(untaken_branch_to(4).execute(), ExecutionResult::HostCall { .. }));
}

#[test]
fn untaken_branch_to_mid_block_panics() {
    assert!(matches!(untaken_branch_to(6).execute(), ExecutionResult::Panic));
}

#[test]
fn branch_that_is_the_last_instruction_panics_even_when_taken() {
    // branch_eq_imm r0 == 0 back to itself: taken, but its fall-through address is past the end
    let mut vm = vm_without_trap(vec![BRANCH_EQ_IMM, 0x10, 0, 0], &[0b1]);
    assert!(matches!(vm.single_step(), StepResult::Panic));
}

#[test]
fn fallthrough_that_is_the_last_instruction_panics() {
    let mut vm = vm_without_trap(vec![FALLTHROUGH], &[0b1]);
    assert!(matches!(vm.single_step(), StepResult::Panic));
}

#[test]
fn djump_past_the_jump_table_panics() {
    // A.22: one entry, so a = 2 jumps to it and a = 4 > |j| * Z_A panics
    let context = VmContext::new(Program::from_vec(vec![FALLTHROUGH]), BitMask::from_bytes(&[0b1], 1), vec![0], None).unwrap();
    assert_eq!(context.djump(2), pvm_core::vm::InstructionResult::Jump(0));
    assert_eq!(context.djump(4), pvm_core::vm::InstructionResult::Panic);
}

#[test]
fn initial_pc_that_is_not_an_instruction_panics_with_pc_zero() {
    // A.1: ecalli 0 at 0, trap at 2. deblob fails for ı = 1 (inside ecalli) and ı = |c| = 3,
    // so the machine panics at pc 0 without charging gas
    for pc in [1, 3] {
        let mut vm = vm_without_trap(vec![ECALLI, 0, 0], &[0b101]);
        vm.state.pc = pc;
        assert!(matches!(vm.execute(), ExecutionResult::Panic));
        assert_eq!((vm.state.pc, vm.state.spent_gas), (0, 0));
    }
}
