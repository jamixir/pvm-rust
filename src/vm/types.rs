use crate::core::{BitMask, Program, Registers, StartSet};
use crate::encoding::DecodeError;
use crate::vm::gas_simulation::block_cost;
use crate::vm::tracer::Tracer;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[derive(Debug, Clone, PartialEq)]
pub enum InstructionResult {
    Continue,
    Jump(usize),
    Halt,
    Panic,
    Fault { page: usize },
    Ecall { call_id: u64 },
}

#[derive(Debug, Clone)]
pub enum StepResult {
    Continue,
    OutOfGas,
    Halt,
    Panic,
    Fault { page: usize },
    Ecall { call_id: u64 },
}

impl From<InstructionResult> for StepResult {
    fn from(instruction_result: InstructionResult) -> Self {
        match instruction_result {
            InstructionResult::Continue => StepResult::Continue,
            InstructionResult::Jump(..) => StepResult::Continue,
            InstructionResult::Halt => StepResult::Halt,
            InstructionResult::Panic => StepResult::Panic,
            InstructionResult::Fault { page } => StepResult::Fault { page },
            InstructionResult::Ecall { call_id } => StepResult::Ecall { call_id },
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VmState {
    pub registers: Registers,
    pub pc: usize,
    pub initial_gas: u64,
    pub spent_gas: u64,
    pub gas_charged: bool,
}

impl VmState {
    pub fn new(registers: Registers, pc: usize, gas: u64) -> Self {
        Self {
            registers,
            pc,
            initial_gas: gas,
            spent_gas: 0,
            gas_charged: false,
        }
    }
}

#[derive(Debug)]
pub struct VmContext {
    pub program: Program,
    pub bitmask: BitMask,
    pub jump_table: Vec<usize>,
    pub start_set: StartSet,
    pub block_costs: Vec<AtomicU32>,
    pub tracer: Option<Tracer>,
}

impl VmContext {
    pub fn new(program: Program, bitmask: BitMask, jump_table: Vec<usize>, tracer: Option<Tracer>) -> Result<Self, DecodeError> {
        let start_set = StartSet::build(&program, &bitmask)?;
        let block_count = start_set.block_number(program.len() - 1) + 1;
        let block_costs = (0..block_count).map(|_| AtomicU32::new(0)).collect();
        Ok(Self { program, bitmask, jump_table, start_set, block_costs, tracer })
    }

    // Formula (A.8) v0.8.0
    // Memoized per block, 0 meaning not yet computed (a block costs at least 1).
    // Two VMs sharing the context may both compute a cost; they store the same value.
    pub fn block_cost(&self, pc: usize) -> u32 {
        let slot = &self.block_costs[self.start_set.block_number(pc)];
        match slot.load(Relaxed) {
            0 => {
                let cost = block_cost(&self.program, &self.bitmask, self.start_set.start_of_block(pc));
                slot.store(cost, Relaxed);
                cost
            }
            cost => cost,
        }
    }

    // Formula (A.20) v0.8.0
    #[inline(always)]
    pub fn static_jump(&self, destination: usize) -> InstructionResult {
        if self.start_set.includes(destination) {
            InstructionResult::Jump(destination)
        } else {
            InstructionResult::Panic
        }
    }

    // Formula (A.21) v0.8.0: both targets must start a block, whether or not the branch is taken
    #[inline(always)]
    pub fn branch(&self, pc: usize, destination: usize, should_branch: bool) -> InstructionResult {
        let next = self.bitmask.next_instruction(pc);
        match (self.start_set.includes(destination) && self.start_set.includes(next), should_branch) {
            (false, _) => InstructionResult::Panic,
            (true, true) => InstructionResult::Jump(destination),
            (true, false) => InstructionResult::Continue,
        }
    }

    pub fn djump(&self, destination: usize) -> InstructionResult {
        match destination {
            0xFFFF0000 => InstructionResult::Halt,
            0 => InstructionResult::Panic,
            // Formula (A.22) v0.8.0: a > |j| * Z_A with Z_A = 2
            destination if destination > self.jump_table.len() * 2 => InstructionResult::Panic,
            _ if destination & 0b1 != 0 => InstructionResult::Panic,
            _ => {
                let jump_to = self.jump_table[(destination >> 1) - 1];
                if self.start_set.includes(jump_to) {
                    InstructionResult::Jump(jump_to)
                } else {
                    InstructionResult::Panic
                }
            }
        }
    }
}

#[derive(Debug)]
pub enum ExecutionResult {
    Halt,
    Panic,
    OutOfGas,
    Fault { page: usize },
    HostCall { call_id: u64 },
}

impl From<StepResult> for ExecutionResult {
    fn from(exit_reason: StepResult) -> Self {
        match exit_reason {
            StepResult::Continue | StepResult::OutOfGas => ExecutionResult::OutOfGas,
            StepResult::Halt => ExecutionResult::Halt,
            StepResult::Panic => ExecutionResult::Panic,
            StepResult::Fault { page } => ExecutionResult::Fault { page },
            StepResult::Ecall { call_id } => ExecutionResult::HostCall { call_id },
        }
    }
}
