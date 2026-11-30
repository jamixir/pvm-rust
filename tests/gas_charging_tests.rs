use pvm_core::vm::gas_simulation::block_cost;
use pvm_core::vm::instructions::opcodes::{ECALLI, FALLTHROUGH, JUMP};
use pvm_core::vm::test_builder::VmTestBuilder;
use pvm_core::vm::Vm;
use pvm_core::ExecutionResult;

fn cost(vm: &Vm, start: usize) -> u64 {
    u64::from(block_cost(&vm.context.program, &vm.context.bitmask, start))
}

// ecalli at 0, trap appended at 2: one block
fn ecalli_then_trap() -> Vm {
    VmTestBuilder::new(vec![ECALLI, 0], &[0b1]).build()
}

#[test]
fn short_gas_stops_before_executing_and_leaves_gas_unchanged() {
    let mut vm = ecalli_then_trap();
    vm.state.initial_gas = cost(&vm, 0) - 1;
    assert!(matches!(vm.execute(), ExecutionResult::OutOfGas));
    assert_eq!((vm.state.spent_gas, vm.state.pc, vm.state.gas_charged), (0, 0, false));
}

#[test]
fn exact_gas_pays_for_the_block() {
    let mut vm = ecalli_then_trap();
    vm.state.initial_gas = cost(&vm, 0);
    assert!(matches!(vm.execute(), ExecutionResult::HostCall { call_id: 0 }));
    assert_eq!(vm.state.spent_gas, vm.state.initial_gas);
}

#[test]
fn a_host_call_leaves_pc_on_the_ecalli() {
    let mut vm = ecalli_then_trap();
    assert!(matches!(vm.execute(), ExecutionResult::HostCall { call_id: 0 }));
    assert_eq!(vm.state.pc, 0);
    vm.state.pc = vm.context.bitmask.next_instruction(vm.state.pc);
    assert_eq!(vm.state.pc, 2);
}

#[test]
fn spent_gas_above_initial_gas_is_out_of_gas() {
    let mut vm = ecalli_then_trap();
    vm.state.spent_gas = vm.state.initial_gas + 1;
    assert!(matches!(vm.execute(), ExecutionResult::OutOfGas));
}

#[test]
fn resuming_after_a_host_call_does_not_charge_again() {
    let mut vm = ecalli_then_trap();
    assert!(matches!(vm.execute(), ExecutionResult::HostCall { .. }));
    assert!(vm.state.gas_charged);
    vm.state.pc = vm.context.bitmask.next_instruction(vm.state.pc);
    assert!(matches!(vm.execute(), ExecutionResult::Panic));
    assert_eq!(vm.state.spent_gas, cost(&vm, 0));
}

// GP #588
#[test]
fn panic_clears_the_flag() {
    let mut vm = ecalli_then_trap();
    vm.execute();
    vm.state.pc = vm.context.bitmask.next_instruction(vm.state.pc);
    vm.execute();
    assert!(!vm.state.gas_charged);
}

#[test]
fn mid_block_pc_pays_for_the_whole_block() {
    let mut vm = ecalli_then_trap();
    vm.state.pc = 2;
    assert!(matches!(vm.execute(), ExecutionResult::Panic));
    assert_eq!(vm.state.spent_gas, cost(&vm, 0));
}

#[test]
fn mid_block_pc_past_the_first_word_pays_for_the_whole_block() {
    // 40 ecallis at 0, 2, .., 78 and a trap at 80: one block spanning two bitset words
    let mut vm = VmTestBuilder::new([ECALLI, 0].repeat(40), &[0b0101_0101; 10]).build();
    vm.state.pc = 70;
    vm.state.initial_gas = 10_000;
    assert!(matches!(vm.execute(), ExecutionResult::HostCall { .. }));
    assert_eq!(vm.state.spent_gas, cost(&vm, 0));
}

#[test]
fn each_block_is_charged_on_entry() {
    let mut vm = VmTestBuilder::new(vec![FALLTHROUGH, FALLTHROUGH], &[0b11]).build();
    assert!(matches!(vm.execute(), ExecutionResult::Panic));
    assert_eq!(vm.state.spent_gas, cost(&vm, 0) + cost(&vm, 1) + cost(&vm, 2));
}

#[test]
fn a_loop_pays_once_per_iteration() {
    // jump to itself
    let mut vm = VmTestBuilder::new(vec![JUMP, 0], &[0b1]).build();
    let per_iteration = cost(&vm, 0);
    vm.state.initial_gas = 4 * per_iteration - 1;
    assert!(matches!(vm.execute(), ExecutionResult::OutOfGas));
    assert_eq!((vm.state.spent_gas, vm.state.pc), (3 * per_iteration, 0));
}
