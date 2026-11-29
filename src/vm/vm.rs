use crate::{
    core::Memory,
    vm::{ExecutionResult, StepResult, VmContext, VmState},
};
use std::sync::Arc;

pub struct Vm {
    pub context: Arc<VmContext>,
    pub memory: Option<Memory>,
    pub state: VmState,
}

impl Vm {
    pub fn new(context: Arc<VmContext>, state: VmState, memory: Option<Memory>) -> Self {
        Self {
            context,
            memory,
            state,
        }
    }

    pub fn test_instance(context: Arc<VmContext>, state: VmState, memory: Option<Memory>) -> Self {
        Self::new(context, state, memory)
    }

    pub fn execute(&mut self) -> ExecutionResult {
        // Formula (A.2) v0.8.0
        // v_inst: ı < |k| ∧ k_ı = 1
        let pc = self.state.pc;
        let exit_reason = if pc >= self.context.program.len() || !self.context.bitmask.is_set(pc) {
            StepResult::Panic
        } else {
            loop {
                match self.single_step_run() {
                    StepResult::Continue => continue,
                    exit_reason => break exit_reason,
                }
            }
        };
        // Formula (A.1) v0.8.0, GP #588: a halted or panicked machine returns pc 0
        // and pays again for its first block
        if matches!(exit_reason, StepResult::Halt | StepResult::Panic) {
            self.state.pc = 0;
            self.state.gas_charged = false;
        }
        ExecutionResult::from(exit_reason)
    }

    pub fn single_step(&mut self) -> StepResult {
        self.single_step_run()
    }

    pub fn get_state(&self) -> &VmState {
        &self.state
    }

    pub fn get_state_mut(&mut self) -> &mut VmState {
        &mut self.state
    }

    pub fn get_memory(&self) -> Option<&Memory> {
        self.memory.as_ref()
    }

    pub fn get_memory_mut(&mut self) -> Option<&mut Memory> {
        self.memory.as_mut()
    }

    pub fn take_memory(&mut self) -> Option<Memory> {
        self.memory.take()
    }
}
