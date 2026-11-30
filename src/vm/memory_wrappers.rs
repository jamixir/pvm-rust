use crate::{
    core::{consts::MEMORY_SIZE, MemoryError},
    vm::{InstructionResult, Vm},
};

// Formula (A.9) v0.8.0: instructions index ram mod 2^32 (host calls do not)
impl Vm {
    #[inline(always)]
    pub fn read_memory(&self, addr: usize, len: usize) -> Result<&[u8], MemoryError> {
        self.memory
            .as_ref()
            .expect("Memory not available")
            .read(addr % MEMORY_SIZE, len)
    }

    #[inline(always)]
    pub fn write_memory(&mut self, addr: usize, data: &[u8]) -> InstructionResult {
        match self
            .memory
            .as_mut()
            .expect("Memory not available")
            .write(addr % MEMORY_SIZE, data)
        {
            Ok(()) => InstructionResult::Continue,
            Err(MemoryError::Fault { page_addr }) => InstructionResult::Fault { page: page_addr },
            Err(MemoryError::Panic) => InstructionResult::Panic,
        }
    }
}
