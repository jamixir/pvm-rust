use crate::core::consts::is_termination_instruction;
use crate::vm::types::StepResult;
use crate::vm::Vm;

impl Vm {
    pub fn single_step_run(&mut self) -> StepResult {
        if self.state.pc >= self.context.program.len() {
            return StepResult::Panic;
        }

        // Formula (A.8) v0.8.0
        if !self.state.gas_charged {
            let cost = u64::from(self.context.block_cost(self.state.pc));
            if cost > self.state.initial_gas.saturating_sub(self.state.spent_gas) {
                return StepResult::OutOfGas;
            }
            self.state.spent_gas += cost;
            self.state.gas_charged = true;
        }

        let opcode = self.context.program[self.state.pc];
        let prev_counter = self.state.pc;

        let exit_reason = self.execute_instruction(opcode);

        // Formula (A.11) v0.8.0: a block-ending instruction makes the next one pay
        if is_termination_instruction(opcode) {
            self.state.gas_charged = false;
        }

        let next_counter = self.next_counter(&exit_reason, prev_counter);

        let exit_reason_ = exit_reason.into();
        self.state.pc = next_counter;

        if let Some(tracer) = self.context.tracer.as_ref() {
            tracer.trace(prev_counter, opcode, &self.state);
        }

        exit_reason_
    }
}
