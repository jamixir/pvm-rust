use crate::core::{consts::is_termination_instruction, BitMask, Program};
use crate::encoding::DecodeError;
use crate::vm::{get_category, InstructionCategory};

#[derive(Debug)]
pub struct StartSet {
    set: Vec<u64>,
}

impl StartSet {
    fn to_index(&self, index: usize) -> (usize, usize) {
        (index >> 6, index & 63)
    }

    fn new(size: usize) -> Self {
        Self {
            set: vec![0u64; size],
        }
    }

    // Formula (A.2) v0.8.0
    // Formula (A.5) v0.8.0
    pub fn build(program: &Program, bitmask: &BitMask) -> Result<Self, DecodeError> {
        let len = program.len();
        let mut start_set = Self::new(len.div_ceil(64));
        start_set.add(0);

        let mut pos = 0;
        loop {
            if pos >= len || !bitmask.is_set(pos) || get_category(program[pos]) == InstructionCategory::Unknown {
                return Err(DecodeError::InvalidProgram);
            }
            let ends_block = is_termination_instruction(program[pos]);
            let next_pos = pos + 1 + bitmask.skip(pos);
            if next_pos >= len {
                return if ends_block { Ok(start_set) } else { Err(DecodeError::InvalidProgram) };
            }
            if ends_block {
                start_set.add(next_pos);
            }
            pos = next_pos;
        }
    }

    #[inline(always)]
    pub fn includes(&self, index: usize) -> bool {
        let (word_index, bit_index) = self.to_index(index);

        if word_index >= self.set.len() {
            return false;
        }

        (self.set[word_index] & (1u64 << bit_index)) != 0
    }

    pub fn add(&mut self, index: usize) {
        self.set_bit(index);
    }

    fn assure_capacity(&mut self, index: usize) {
        if index >= self.set.len() {
            self.set.resize(index + 1, 0);
        }
    }

    fn set_bit(&mut self, index: usize) {
        let (word_index, bit_index) = self.to_index(index);

        self.assure_capacity(word_index);

        self.set[word_index] |= 1u64 << bit_index;
    }
}
