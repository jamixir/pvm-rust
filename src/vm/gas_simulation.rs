use crate::core::{consts::is_termination_instruction, BitMask, Program};
use crate::vm::gas_cost::{instruction_cost, InstructionCost, Units};
use crate::vm::instructions::opcodes::MOVE_REG;

// Formula (A.54) v0.8.0
const ALL_UNITS: Units = Units { alu: 4, load: 4, store: 4, mul: 1, div: 1 };
const DECODE_SLOTS: u32 = 4;
const STARTS_PER_CYCLE: u32 = 5;

// Formula (A.55) v0.8.0
const REORDER_BUFFER_SIZE: usize = 32;

// DEC, WAIT, EXE, FIN, ∅
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Decoded,
    Waiting,
    Executing,
    Finished,
    Retired,
}

// Formula (A.50) v0.8.0
struct Entry {
    stage: Stage,
    cycles_left: u32,
    deps: Vec<usize>,
    writes: u16,
    units: Units,
}

// Formula (A.49) v0.8.0
struct Simulation<'a> {
    program: &'a Program,
    bitmask: &'a BitMask,
    next: Option<usize>,
    cycle: u32,
    decode_slots: u32,
    starts_left: u32,
    free_units: Units,
    entries: Vec<Entry>,
    first_live: usize,
}

impl Simulation<'_> {
    fn live(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries.iter().enumerate().skip(self.first_live)
    }

    // Formula (A.57) v0.8.0
    fn decode_move(&mut self, pc: usize, cost: InstructionCost) {
        for entry in &mut self.entries[self.first_live..] {
            if entry.writes & cost.src != 0 {
                entry.writes |= cost.dst;
            } else {
                entry.writes &= !cost.dst;
            }
        }
        self.decode_slots -= 1;
        self.next = Some(self.bitmask.next_instruction(pc));
    }

    // Formula (A.58) v0.8.0
    fn decode(&mut self, pc: usize, cost: InstructionCost) {
        let deps = self.live().filter(|(_, e)| e.writes & cost.src != 0).map(|(j, _)| j).collect();
        for entry in &mut self.entries[self.first_live..] {
            entry.writes &= !cost.dst;
        }
        self.entries.push(Entry { stage: Stage::Decoded, cycles_left: cost.cycles, deps, writes: cost.dst, units: cost.units });
        self.decode_slots -= cost.decode_slots;
        self.next = if is_termination_instruction(self.program[pc]) { None } else { Some(self.bitmask.next_instruction(pc)) };
    }

    // Formula (A.60) v0.8.0
    fn ready(&self) -> Option<usize> {
        self.live()
            .find(|(_, e)| e.stage == Stage::Waiting && e.units.fits_in(self.free_units) && e.deps.iter().all(|&k| self.entries[k].cycles_left == 0))
            .map(|(j, _)| j)
    }

    // Formula (A.59) v0.8.0
    fn start(&mut self, j: usize) {
        self.starts_left -= 1;
        self.free_units = self.free_units - self.entries[j].units;
        self.entries[j].stage = Stage::Executing;
    }

    // Formula (A.61) v0.8.0
    fn tick(&mut self) {
        self.decode_slots = DECODE_SLOTS;
        self.starts_left = STARTS_PER_CYCLE;
        self.cycle += 1;
        let mut done_so_far = true;
        for entry in &mut self.entries[self.first_live..] {
            let executing = entry.stage == Stage::Executing;
            if executing && entry.cycles_left == 1 {
                self.free_units = self.free_units + entry.units;
            }
            done_so_far &= matches!(entry.stage, Stage::Finished | Stage::Retired);
            entry.stage = match entry.stage {
                _ if done_so_far => Stage::Retired,
                Stage::Decoded => Stage::Waiting,
                Stage::Executing if entry.cycles_left == 0 => Stage::Finished,
                stage => stage,
            };
            if executing && entry.cycles_left > 0 {
                entry.cycles_left -= 1;
            }
        }
        while self.entries.get(self.first_live).is_some_and(|e| e.stage == Stage::Retired) {
            self.first_live += 1;
        }
    }
}

// Formula (A.54) v0.8.0
pub fn block_cost(program: &Program, bitmask: &BitMask, start: usize) -> u32 {
    let mut sim = Simulation {
        program,
        bitmask,
        next: Some(start),
        cycle: 0,
        decode_slots: DECODE_SLOTS,
        starts_left: STARTS_PER_CYCLE,
        free_units: ALL_UNITS,
        entries: Vec::new(),
        first_live: 0,
    };
    // Formula (A.55) v0.8.0
    loop {
        let live = sim.live().count();
        if let Some(pc) = sim.next {
            let cost = instruction_cost(program, bitmask, pc);
            if cost.decode_slots <= sim.decode_slots && live < REORDER_BUFFER_SIZE {
                // Formula (A.56) v0.8.0
                if program[pc] == MOVE_REG {
                    sim.decode_move(pc, cost);
                } else {
                    sim.decode(pc, cost);
                }
                continue;
            }
        }
        if sim.starts_left > 0 {
            if let Some(j) = sim.ready() {
                sim.start(j);
                continue;
            }
        }
        if sim.next.is_none() && live == 0 {
            return sim.cycle.saturating_sub(3).max(1);
        }
        sim.tick();
    }
}
