use crate::core::{BitMask, Program};
use crate::vm::instructions::opcodes::*;
use crate::vm::utils::{decode_bytes, unsigned_to_signed};
use crate::vm::{get_category, InstructionCategory};
use std::ops::{Add, Sub};

const A: u8 = 1;
const B: u8 = 2;
const D: u8 = 4;

const NO_UNITS: Units = Units { alu: 0, load: 0, store: 0, mul: 0, div: 0 };
const ALU: Units = Units { alu: 1, ..NO_UNITS };
const TWO_ALU: Units = Units { alu: 2, ..NO_UNITS };
const ALU_LOAD: Units = Units { load: 1, ..ALU };
const ALU_STORE: Units = Units { store: 1, ..ALU };
const ALU_MUL: Units = Units { mul: 1, ..ALU };
const ALU_DIV: Units = Units { div: 1, ..ALU };

// Formula (A.64) v0.8.0
const MEMORY_CYCLES: u8 = 25;

// Formula (A.51) v0.8.0
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Units {
    pub alu: u8,
    pub load: u8,
    pub store: u8,
    pub mul: u8,
    pub div: u8,
}

// Formula (A.58) v0.8.0
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstructionCost {
    pub cycles: u32,       // č
    pub decode_slots: u32, // ď
    pub units: Units,      // x̌
    pub src: u16,          // š
    pub dst: u16,          // ř
}

#[derive(Clone, Copy)]
enum Cycles {
    Fixed(u8),
    BranchImm,
    BranchReg,
}

#[derive(Clone, Copy)]
enum Slots {
    Always(u8),
    // Formula (A.62) v0.8.0
    IfDstIsSrc(u8, u8),
    // Formula (A.63) v0.8.0
    IfDstIsFirstSrc(u8, u8),
}

#[derive(Clone, Copy)]
struct OpcodeCost {
    cycles: Cycles,
    slots: Slots,
    units: Units,
    reads: u8,
    writes: u8,
}

impl Units {
    // Formula (A.53) v0.8.0
    pub fn fits_in(self, free: Units) -> bool {
        self.alu <= free.alu && self.load <= free.load && self.store <= free.store && self.mul <= free.mul && self.div <= free.div
    }
}

// Formula (A.52) v0.8.0
impl Add for Units {
    type Output = Units;
    fn add(self, other: Units) -> Units {
        Units {
            alu: self.alu + other.alu,
            load: self.load + other.load,
            store: self.store + other.store,
            mul: self.mul + other.mul,
            div: self.div + other.div,
        }
    }
}

// Formula (A.52) v0.8.0
impl Sub for Units {
    type Output = Units;
    fn sub(self, other: Units) -> Units {
        Units {
            alu: self.alu - other.alu,
            load: self.load - other.load,
            store: self.store - other.store,
            mul: self.mul - other.mul,
            div: self.div - other.div,
        }
    }
}

// Section A.10 v0.8.0
fn opcode_cost(opcode: u8) -> Option<OpcodeCost> {
    use Cycles::*;
    use Slots::*;
    Some(match opcode {
        MOVE_REG => OpcodeCost { cycles: Fixed(0), slots: Always(1), units: NO_UNITS, reads: A, writes: D },

        AND | XOR | OR | ADD_64 | SUB_64 => OpcodeCost { cycles: Fixed(1), slots: IfDstIsSrc(1, 2), units: ALU, reads: A | B, writes: D },
        ADD_32 | SUB_32 => OpcodeCost { cycles: Fixed(2), slots: IfDstIsSrc(2, 3), units: ALU, reads: A | B, writes: D },

        AND_IMM | XOR_IMM | OR_IMM | ADD_IMM_64 | SHLO_R_IMM_64 | SHAR_R_IMM_64 | SHLO_L_IMM_64 | ROT_R_64_IMM => OpcodeCost { cycles: Fixed(1), slots: IfDstIsSrc(1, 2), units: ALU, reads: B, writes: A },
        REVERSE_BYTES => OpcodeCost { cycles: Fixed(1), slots: IfDstIsSrc(1, 2), units: ALU, reads: A, writes: D },
        ADD_IMM_32 | SHLO_R_IMM_32 | SHAR_R_IMM_32 | SHLO_L_IMM_32 | ROT_R_32_IMM => OpcodeCost { cycles: Fixed(2), slots: IfDstIsSrc(2, 3), units: ALU, reads: B, writes: A },

        COUNT_SET_BITS_64 | COUNT_SET_BITS_32 | LEADING_ZERO_BITS_64 | LEADING_ZERO_BITS_32 | SIGN_EXTEND_8 | SIGN_EXTEND_16 | ZERO_EXTEND_16 => OpcodeCost { cycles: Fixed(1), slots: Always(1), units: ALU, reads: A, writes: D },
        TRAILING_ZERO_BITS_64 | TRAILING_ZERO_BITS_32 => OpcodeCost { cycles: Fixed(2), slots: Always(1), units: TWO_ALU, reads: A, writes: D },

        SHLO_L_64 | SHLO_R_64 | SHAR_R_64 | ROT_L_64 | ROT_R_64 => OpcodeCost { cycles: Fixed(1), slots: IfDstIsFirstSrc(2, 3), units: ALU, reads: A | B, writes: D },
        SHLO_L_32 | SHLO_R_32 | SHAR_R_32 | ROT_L_32 | ROT_R_32 => OpcodeCost { cycles: Fixed(2), slots: IfDstIsFirstSrc(3, 4), units: ALU, reads: A | B, writes: D },
        SHLO_L_IMM_ALT_64 | SHLO_R_IMM_ALT_64 | SHAR_R_IMM_ALT_64 | ROT_R_64_IMM_ALT => OpcodeCost { cycles: Fixed(1), slots: Always(3), units: ALU, reads: B, writes: A },
        SHLO_L_IMM_ALT_32 | SHLO_R_IMM_ALT_32 | SHAR_R_IMM_ALT_32 | ROT_R_32_IMM_ALT => OpcodeCost { cycles: Fixed(2), slots: Always(4), units: ALU, reads: B, writes: A },

        SET_LT_U | SET_LT_S => OpcodeCost { cycles: Fixed(3), slots: Always(3), units: ALU, reads: A | B, writes: D },
        SET_LT_U_IMM | SET_LT_S_IMM | SET_GT_U_IMM | SET_GT_S_IMM => OpcodeCost { cycles: Fixed(3), slots: Always(3), units: ALU, reads: B, writes: A },

        CMOV_IZ | CMOV_NZ => OpcodeCost { cycles: Fixed(2), slots: Always(2), units: ALU, reads: A | B | D, writes: D },
        CMOV_IZ_IMM | CMOV_NZ_IMM => OpcodeCost { cycles: Fixed(2), slots: Always(3), units: ALU, reads: A | B, writes: A },

        MAX | MAX_U | MIN | MIN_U => OpcodeCost { cycles: Fixed(3), slots: IfDstIsSrc(2, 3), units: ALU, reads: A | B, writes: D },

        LOAD_IND_U8 | LOAD_IND_I8 | LOAD_IND_U16 | LOAD_IND_I16 | LOAD_IND_U32 | LOAD_IND_I32 | LOAD_IND_U64 => OpcodeCost { cycles: Fixed(MEMORY_CYCLES), slots: Always(1), units: ALU_LOAD, reads: B, writes: A },
        LOAD_U8 | LOAD_I8 | LOAD_U16 | LOAD_I16 | LOAD_U32 | LOAD_I32 | LOAD_U64 => OpcodeCost { cycles: Fixed(MEMORY_CYCLES), slots: Always(1), units: ALU_LOAD, reads: 0, writes: A },
        STORE_IMM_IND_U8 | STORE_IMM_IND_U16 | STORE_IMM_IND_U32 | STORE_IMM_IND_U64 => OpcodeCost { cycles: Fixed(MEMORY_CYCLES), slots: Always(1), units: ALU_STORE, reads: A, writes: 0 },
        STORE_IND_U8 | STORE_IND_U16 | STORE_IND_U32 | STORE_IND_U64 => OpcodeCost { cycles: Fixed(MEMORY_CYCLES), slots: Always(1), units: ALU_STORE, reads: A | B, writes: 0 },
        STORE_IMM_U8 | STORE_IMM_U16 | STORE_IMM_U32 | STORE_IMM_U64 => OpcodeCost { cycles: Fixed(MEMORY_CYCLES), slots: Always(1), units: ALU_STORE, reads: 0, writes: 0 },
        STORE_U8 | STORE_U16 | STORE_U32 | STORE_U64 => OpcodeCost { cycles: Fixed(MEMORY_CYCLES), slots: Always(1), units: ALU_STORE, reads: A, writes: 0 },

        BRANCH_EQ | BRANCH_NE | BRANCH_LT_U | BRANCH_LT_S | BRANCH_GE_U | BRANCH_GE_S => OpcodeCost { cycles: BranchReg, slots: Always(1), units: ALU, reads: A | B, writes: 0 },
        BRANCH_EQ_IMM | BRANCH_NE_IMM | BRANCH_LT_U_IMM | BRANCH_LE_U_IMM | BRANCH_GE_U_IMM | BRANCH_GT_U_IMM | BRANCH_LT_S_IMM | BRANCH_LE_S_IMM | BRANCH_GE_S_IMM | BRANCH_GT_S_IMM => OpcodeCost { cycles: BranchImm, slots: Always(1), units: ALU, reads: A, writes: 0 },

        DIV_U_32 | DIV_S_32 | REM_U_32 | REM_S_32 | DIV_U_64 | DIV_S_64 | REM_U_64 | REM_S_64 => OpcodeCost { cycles: Fixed(60), slots: Always(4), units: ALU_DIV, reads: A | B, writes: D },

        AND_INV | OR_INV => OpcodeCost { cycles: Fixed(2), slots: Always(3), units: ALU, reads: A | B, writes: D },
        XNOR => OpcodeCost { cycles: Fixed(2), slots: IfDstIsSrc(2, 3), units: ALU, reads: A | B, writes: D },
        NEG_ADD_IMM_64 => OpcodeCost { cycles: Fixed(2), slots: Always(3), units: ALU, reads: B, writes: A },
        NEG_ADD_IMM_32 => OpcodeCost { cycles: Fixed(3), slots: Always(4), units: ALU, reads: B, writes: A },
        LOAD_IMM => OpcodeCost { cycles: Fixed(1), slots: Always(1), units: NO_UNITS, reads: 0, writes: A },
        LOAD_IMM_64 => OpcodeCost { cycles: Fixed(1), slots: Always(2), units: NO_UNITS, reads: 0, writes: A },

        MUL_64 => OpcodeCost { cycles: Fixed(3), slots: IfDstIsSrc(1, 2), units: ALU_MUL, reads: A | B, writes: D },
        MUL_32 => OpcodeCost { cycles: Fixed(4), slots: IfDstIsSrc(2, 3), units: ALU_MUL, reads: A | B, writes: D },
        MUL_IMM_64 => OpcodeCost { cycles: Fixed(3), slots: IfDstIsSrc(1, 2), units: ALU_MUL, reads: B, writes: A },
        MUL_IMM_32 => OpcodeCost { cycles: Fixed(4), slots: IfDstIsSrc(2, 3), units: ALU_MUL, reads: B, writes: A },
        MUL_UPPER_S_S | MUL_UPPER_U_U => OpcodeCost { cycles: Fixed(4), slots: Always(4), units: ALU_MUL, reads: A | B, writes: D },
        MUL_UPPER_S_U => OpcodeCost { cycles: Fixed(6), slots: Always(4), units: ALU_MUL, reads: A | B, writes: D },

        TRAP | FALLTHROUGH => OpcodeCost { cycles: Fixed(2), slots: Always(1), units: NO_UNITS, reads: 0, writes: 0 },
        UNLIKELY => OpcodeCost { cycles: Fixed(40), slots: Always(1), units: NO_UNITS, reads: 0, writes: 0 },
        JUMP => OpcodeCost { cycles: Fixed(15), slots: Always(1), units: NO_UNITS, reads: 0, writes: 0 },
        LOAD_IMM_JUMP => OpcodeCost { cycles: Fixed(15), slots: Always(1), units: NO_UNITS, reads: 0, writes: A },
        JUMP_IND => OpcodeCost { cycles: Fixed(22), slots: Always(1), units: NO_UNITS, reads: A, writes: 0 },
        LOAD_IMM_JUMP_IND => OpcodeCost { cycles: Fixed(22), slots: Always(1), units: NO_UNITS, reads: B, writes: A },

        ECALLI => OpcodeCost { cycles: Fixed(100), slots: Always(4), units: ALU, reads: 0, writes: 0 },
        _ => return None,
    })
}

pub fn has_cost(opcode: u8) -> bool {
    opcode_cost(opcode).is_some()
}

// Formula (A.4) v0.8.0
fn byte(program: &Program, i: usize) -> u8 {
    program.as_slice().get(i).copied().unwrap_or(0)
}

// r_A, r_B, r_D
fn operand_regs(program: &Program, pc: usize) -> [u8; 3] {
    let lo = (byte(program, pc + 1) & 15).min(12);
    let hi = (byte(program, pc + 1) >> 4).min(12);
    let b2 = (byte(program, pc + 2) & 15).min(12);
    match get_category(byte(program, pc)) {
        // Formula (A.35) v0.8.1
        InstructionCategory::ThreeRegisters => [lo, hi, b2],
        // Formula (A.31) v0.8.0
        InstructionCategory::TwoRegisters => [hi, 0, lo],
        // Formulas (A.32)-(A.34) v0.8.0
        InstructionCategory::TwoRegistersOneImmediate
        | InstructionCategory::TwoRegistersOneOffset
        | InstructionCategory::TwoRegistersTwoImmediates => [lo, hi, 0],
        // Formulas (A.25)-(A.30) v0.8.0
        _ => [lo, 0, 0],
    }
}

// Formula (A.50) v0.8.0
fn regs(roles: u8, [r_a, r_b, r_d]: [u8; 3]) -> u16 {
    let mut set = 0;
    if roles & A != 0 {
        set |= 1 << r_a;
    }
    if roles & B != 0 {
        set |= 1 << r_b;
    }
    if roles & D != 0 {
        set |= 1 << r_d;
    }
    set
}

// Formula (A.30) v0.8.0
// Formula (A.33) v0.8.0
fn branch_target(program: &Program, pc: usize, at: usize, len: usize) -> i64 {
    pc as i64 + unsigned_to_signed(decode_bytes(program, at, len), len)
}

// Formula (A.65) v0.8.0
fn branch_cycles(program: &Program, pc: usize, skip: usize, target: i64) -> u32 {
    let next_op = byte(program, pc + 1 + skip);
    // ζ is undefined below 0, read as trap
    let target_op = usize::try_from(target).map_or(TRAP, |t| byte(program, t));
    if is_trap_or_unlikely(next_op) || is_trap_or_unlikely(target_op) {
        1
    } else {
        20
    }
}

fn is_trap_or_unlikely(opcode: u8) -> bool {
    opcode == TRAP || opcode == UNLIKELY
}

// Formula (A.58) v0.8.0
pub fn instruction_cost(program: &Program, bitmask: &BitMask, pc: usize) -> InstructionCost {
    let cost = opcode_cost(byte(program, pc)).expect("validated program has only known opcodes");
    let operands = operand_regs(program, pc);
    let src = regs(cost.reads, operands);
    let dst = regs(cost.writes, operands);

    let cycles = match cost.cycles {
        Cycles::Fixed(c) => u32::from(c),
        // Formula (A.30) v0.8.0
        Cycles::BranchImm => {
            let skip = bitmask.skip(pc);
            let l_x = usize::from(byte(program, pc + 1) >> 4 & 7).min(4);
            let l_y = skip.saturating_sub(l_x + 1).min(4);
            branch_cycles(program, pc, skip, branch_target(program, pc, pc + 2 + l_x, l_y))
        }
        // Formula (A.33) v0.8.0
        Cycles::BranchReg => {
            let skip = bitmask.skip(pc);
            let l_x = skip.saturating_sub(1).min(4);
            branch_cycles(program, pc, skip, branch_target(program, pc, pc + 2, l_x))
        }
    };

    let decode_slots = u32::from(match cost.slots {
        Slots::Always(d) => d,
        Slots::IfDstIsSrc(a, b) => if src & dst != 0 { a } else { b },
        Slots::IfDstIsFirstSrc(a, b) => if operands[0] == operands[2] { a } else { b },
    });

    InstructionCost { cycles, decode_slots, units: cost.units, src, dst }
}
