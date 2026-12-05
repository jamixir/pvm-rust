use pvm_core::core::{BitMask, Program};
use pvm_core::vm::gas_cost::{has_cost, instruction_cost, InstructionCost, Units};
use pvm_core::vm::instructions::opcodes::*;
use pvm_core::vm::{get_category, InstructionCategory};

fn cost(code: &[u8], starts: &[usize]) -> InstructionCost {
    let mut bits = vec![0u8; code.len().div_ceil(8)];
    starts.iter().for_each(|&i| bits[i / 8] |= 1 << (i % 8));
    let program = Program::from_vec(code.to_vec());
    let bitmask = BitMask::from_bytes(&bits, program.len());
    instruction_cost(&program, &bitmask, 0)
}

fn alu(n: u8) -> Units {
    Units { alu: n, ..Units::default() }
}

fn regs(rs: &[u8]) -> u16 {
    rs.iter().fold(0, |m, r| m | 1 << r)
}

#[test]
fn every_known_opcode_has_a_cost_row() {
    for op in 0..=255u8 {
        assert_eq!(has_cost(op), get_category(op) != InstructionCategory::Unknown, "opcode {op}");
    }
}

#[test]
fn three_register_add_reads_a_b_writes_d() {
    // add_64 r7 = r8 + r9
    let c = cost(&[ADD_64, 0x98, 7, TRAP], &[0, 3]);
    assert_eq!((c.cycles, c.decode_slots, c.units), (1, 2, alu(1)));
    assert_eq!((c.src, c.dst), (regs(&[8, 9]), regs(&[7])));
}

#[test]
fn overlapping_destination_takes_fewer_decode_slots() {
    // add_64 r8 = r8 + r9
    assert_eq!(cost(&[ADD_64, 0x98, 8, TRAP], &[0, 3]).decode_slots, 1);
}

#[test]
fn three_register_destination_ignores_the_high_nibble() {
    // add_64 r7 = r8 + r9, written as 0x17
    assert_eq!(cost(&[ADD_64, 0x98, 0x17, TRAP], &[0, 3]).dst, regs(&[7]));
    // add_64 r8 = r8 + r9, written as 0x18
    assert_eq!(cost(&[ADD_64, 0x98, 0x18, TRAP], &[0, 3]).decode_slots, 1);
    // 0xFD: 13 clamps to r12
    assert_eq!(cost(&[ADD_64, 0x98, 0xFD, TRAP], &[0, 3]).dst, regs(&[12]));
}

#[test]
fn cmov_reads_its_destination() {
    // cmov_iz r7 = r8 if r9 == 0
    let c = cost(&[CMOV_IZ, 0x98, 7, TRAP], &[0, 3]);
    assert_eq!((c.src, c.dst), (regs(&[7, 8, 9]), regs(&[7])));
    // cmov_iz_imm r1 = imm if r2 == 0
    let c = cost(&[CMOV_IZ_IMM, 0x21, 5, TRAP], &[0, 3]);
    assert_eq!((c.src, c.dst), (regs(&[1, 2]), regs(&[1])));
}

#[test]
fn shift_decode_slots_only_compare_first_source_with_destination() {
    // shlo_l_64 r7 = r7 << r8
    assert_eq!(cost(&[SHLO_L_64, 0x87, 7, TRAP], &[0, 3]).decode_slots, 2);
    // shlo_l_64 r7 = r8 << r7: the second source overlaps, which does not count
    assert_eq!(cost(&[SHLO_L_64, 0x78, 7, TRAP], &[0, 3]).decode_slots, 3);
}

#[test]
fn two_register_instructions_put_destination_in_low_nibble() {
    // move_reg r7 = r8
    let c = cost(&[MOVE_REG, 0x87, TRAP], &[0, 2]);
    assert_eq!((c.cycles, c.src, c.dst), (0, regs(&[8]), regs(&[7])));
}

#[test]
fn loads_and_stores_use_an_alu() {
    let c = cost(&[LOAD_IND_U8, 0x21, 0, TRAP], &[0, 3]);
    assert_eq!((c.cycles, c.units, c.src, c.dst), (25, Units { load: 1, ..alu(1) }, regs(&[2]), regs(&[1])));
    let c = cost(&[STORE_IND_U8, 0x21, 0, TRAP], &[0, 3]);
    assert_eq!((c.cycles, c.units, c.src, c.dst), (25, Units { store: 1, ..alu(1) }, regs(&[1, 2]), 0));
}

#[test]
fn trailing_zero_bits_takes_two_alus() {
    assert_eq!(cost(&[TRAILING_ZERO_BITS_64, 0x87, TRAP], &[0, 2]).units, alu(2));
}

#[test]
fn branch_is_cheap_when_either_target_is_unlikely_or_trap() {
    // branch_eq_imm r0, 42, target 5; fallthrough at 4
    let at = |four: u8, five: u8| cost(&[BRANCH_EQ_IMM, 0x10, 42, 5, four, five], &[0, 4, 5]).cycles;
    assert_eq!(at(FALLTHROUGH, TRAP), 1);
    assert_eq!(at(TRAP, FALLTHROUGH), 1);
    assert_eq!(at(UNLIKELY, FALLTHROUGH), 1);
    assert_eq!(at(FALLTHROUGH, UNLIKELY), 1);
    assert_eq!(at(FALLTHROUGH, FALLTHROUGH), 20);

    // branch_eq r1, r2, target 4; fallthrough at 3
    let reg = |three: u8, four: u8| cost(&[BRANCH_EQ, 0x21, 4, three, four], &[0, 3, 4]).cycles;
    assert_eq!(reg(FALLTHROUGH, TRAP), 1);
    assert_eq!(reg(FALLTHROUGH, FALLTHROUGH), 20);
}

#[test]
fn branch_target_past_the_end_reads_as_trap() {
    // target 100 is past the code, where ζ is zero, i.e. trap
    assert_eq!(cost(&[BRANCH_EQ_IMM, 0x10, 42, 100, FALLTHROUGH], &[0, 4]).cycles, 1);
}

#[test]
fn branch_target_before_the_start_reads_as_trap() {
    // target -5 is before the code
    assert_eq!(cost(&[BRANCH_EQ_IMM, 0x10, 42, 0xFB, FALLTHROUGH], &[0, 4]).cycles, 1);
}
