use crate::core::{BitMask, Memory, Program, Registers, StartSet};
use crate::vm::instructions::opcodes::TRAP;
use crate::vm::{Vm, VmContext, VmState};
use std::sync::Arc;

pub struct VmTestBuilder {
    program: Program,
    bitmask: BitMask,
    registers: Registers,
    pc: usize,
    gas: u64,
    jump_table: Vec<usize>,
    memory: Option<Memory>,
}

impl VmTestBuilder {
    // Appends a trap so a single-instruction test program passes validation
    pub fn new(mut program_vec: Vec<u8>, bitmask_bytes: &[u8]) -> Self {
        let trap_at = program_vec.len();
        program_vec.push(TRAP);
        let mut bitmask_bytes = bitmask_bytes.to_vec();
        bitmask_bytes.resize(bitmask_bytes.len().max(trap_at / 8 + 1), 0);
        bitmask_bytes[trap_at / 8] |= 1 << (trap_at % 8);

        let program = Program::from_vec(program_vec);
        let bitmask = BitMask::from_bytes(&bitmask_bytes, program.len());

        Self {
            program,
            bitmask,
            registers: Registers::new(),
            pc: 0,
            gas: 1000,
            jump_table: Vec::new(),
            memory: Some(Memory::test_memory(33)),
        }
    }

    pub fn with_registers(mut self, registers: Registers) -> Self {
        self.registers = registers;
        self
    }

    pub fn with_jump_table(mut self, jump_table: Vec<usize>) -> Self {
        self.jump_table = jump_table;
        self
    }

    pub fn with_memory(mut self, memory: Memory) -> Self {
        self.memory = Some(memory);
        self
    }

    pub fn build(self) -> Vm {
        let start_set = StartSet::build(&self.program, &self.bitmask).expect("Invalid program");

        let context = Arc::new(VmContext {
            program: self.program,
            bitmask: self.bitmask,
            jump_table: self.jump_table,
            start_set,
            tracer: None,
        });

        let state = VmState::new(self.registers, self.pc, self.gas);

        Vm::test_instance(context, state, self.memory)
    }
}

pub const TEST_ADDR: u32 = 0x10E00;
