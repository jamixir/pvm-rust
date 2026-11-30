use crate::core::{consts::is_termination_instruction, BitMask, Program};
use crate::encoding::DecodeError;
use crate::vm::{get_category, InstructionCategory};

#[derive(Debug)]
pub struct StartSet {
    set: Vec<u64>,
    // starts_before[w]: block starts in words 0..w
    starts_before: Vec<u32>,
}

impl StartSet {
    fn to_index(&self, index: usize) -> (usize, usize) {
        (index >> 6, index & 63)
    }

    fn new(size: usize) -> Self {
        Self {
            set: vec![0u64; size],
            starts_before: Vec::new(),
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
            let next_pos = bitmask.next_instruction(pos);
            if next_pos >= len {
                if !ends_block {
                    return Err(DecodeError::InvalidProgram);
                }
                let mut count = 0;
                start_set.starts_before = start_set.set.iter().map(|word| {
                    let before = count;
                    count += word.count_ones();
                    before
                }).collect();
                return Ok(start_set);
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

    // Formula (A.6) v0.8.0
    pub fn start_of_block(&self, index: usize) -> usize {
        let (mut word, bit) = self.to_index(index);
        let at_or_below_mask = u64::MAX >> (63 - bit);
        let mut block_starts = self.set[word] & at_or_below_mask;
        // index 0 is always a start, so this stops
        while block_starts == 0 {
            word -= 1;
            block_starts = self.set[word];
        }
        let highest_bit = 63 - block_starts.leading_zeros() as usize;
        word * 64 + highest_bit
    }

    // Number of the basic block holding index: block starts at or below it, minus one
    pub fn block_number(&self, index: usize) -> usize {
        let (word, bit) = self.to_index(index);
        let at_or_below_mask = u64::MAX >> (63 - bit);
        self.starts_before[word] as usize + (self.set[word] & at_or_below_mask).count_ones() as usize - 1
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
