use crate::encoding::decode_natural;
use crate::{Memory, Permission, Registers};

pub enum InitializeProgramError {
    InsufficientBytes,
    InvalidProgram,
}

#[derive(Debug, Clone)]
pub struct ProgramSegments<'a> {
    pub ro_data: &'a [u8],
    pub rw_data: &'a [u8],
    pub z: usize,
    pub s: usize,
    pub code: &'a [u8],
}

// Formula (A.41) v0.8.1: Y, args up to Z_I bytes
pub fn initialize_program(
    linked_program: &[u8],
    args: &[u8],
) -> Option<(Vec<u8>, Registers, Memory)> {
    if args.len() > crate::core::consts::ZI {
        return None;
    }
    let program_segments = parse_program_segments(linked_program).ok()?;
    let registers = create_initial_registers(args.len());
    let memory = construct_memory(&program_segments, args);
    let code = program_segments.code.to_vec();
    Some((code, registers, memory))
}

// Formula (A.42) v0.8.1
// E(↕m) ⌢ E3(|o|) ⌢ E3(|w|) ⌢ E2(z) ⌢ E3(s) ⌢ o ⌢ w ⌢ E4(|p|) ⌢ p = j
pub fn parse_program_segments<'a>(blob: &'a [u8]) -> Result<ProgramSegments<'a>, InitializeProgramError> {
    let program = skip_metadata(blob)?;
    if program.len() < 15 {
        return Err(InitializeProgramError::InsufficientBytes);
    }

    let o_size = u32::from_le_bytes([program[0], program[1], program[2], 0]) as usize;
    let w_size = u32::from_le_bytes([program[3], program[4], program[5], 0]) as usize;
    let z = u16::from_le_bytes([program[6], program[7]]) as usize;
    let s = u32::from_le_bytes([program[8], program[9], program[10], 0]) as usize;

    let mut offset = 11usize;

    // 4 bytes for c
    if program.len() < offset + o_size + w_size + 4 {
        return Err(InitializeProgramError::InvalidProgram);
    }

    let o = &program[offset..offset + o_size];
    offset += o_size;
    let w = &program[offset..offset + w_size];
    offset += w_size;
    let c_size = u32::from_le_bytes([
        program[offset],
        program[offset + 1],
        program[offset + 2],
        program[offset + 3],
    ]) as usize;

    offset += 4;

    // Formula (A.42) v0.8.1: no bytes after the code
    if program.len() != c_size + offset {
        return Err(InitializeProgramError::InvalidProgram);
    }
    let c = &program[offset..offset + c_size];

    Ok(ProgramSegments {
        ro_data: o,
        rw_data: w,
        z,
        s,
        code: c,
    })
}

// The metadata m is opaque and Y does not return it
fn skip_metadata(blob: &[u8]) -> Result<&[u8], InitializeProgramError> {
    let (m_len, rest) = decode_natural(blob).map_err(|_| InitializeProgramError::InvalidProgram)?;
    usize::try_from(m_len)
        .ok()
        .and_then(|m_len| rest.get(m_len..))
        .ok_or(InitializeProgramError::InsufficientBytes)
}

/// Construct memory layout from program segments and args
pub fn construct_memory(program_segments: &ProgramSegments, args: &[u8]) -> Memory {
    use crate::core::consts::{LAYOUT_BUFFER_SIZE, MAX_ADDR, MIN_ADDR, PAGE_SIZE, ZP, ZZ};

    #[inline]
    fn align_to_min_addr(x: usize) -> usize {
        x.div_ceil(ZZ) * ZZ
    }
    #[inline]
    fn align_to_page_size(x: usize) -> usize {
        x.div_ceil(ZP) * ZP
    }

    let mut builder = Memory::builder();
    let ro_data = program_segments.ro_data;
    let rw_data = program_segments.rw_data;
    let z = program_segments.z;
    let s = program_segments.s;

    // Compute boundaries
    let ro_start = MIN_ADDR;
    let ro_len = align_to_page_size(ro_data.len());

    let rw_start = 2 * MIN_ADDR + align_to_min_addr(ro_data.len());
    let rw_len = align_to_page_size(rw_data.len()) + z * PAGE_SIZE;

    let stack_start = MAX_ADDR - 2 * MIN_ADDR - LAYOUT_BUFFER_SIZE - align_to_page_size(s);
    let stack_len = align_to_page_size(s);

    let args_start = MAX_ADDR - MIN_ADDR - LAYOUT_BUFFER_SIZE;
    let args_len = align_to_page_size(args.len());

    // Read-only data
    builder
        .get_mut_slice(ro_start, ro_data.len())
        .copy_from_slice(ro_data);
    //  Read-write data
    builder
        .get_mut_slice(rw_start, rw_data.len())
        .copy_from_slice(rw_data);
    //  Args
    builder
        .get_mut_slice(args_start, args.len())
        .copy_from_slice(args);

    builder.set_access(ro_start, ro_len, Permission::Read);
    builder.set_access(rw_start, rw_len, Permission::ReadWrite);
    builder.set_access(stack_start, stack_len, Permission::ReadWrite);
    builder.set_access(args_start, args_len, Permission::Read);

    builder.build()
}

fn create_initial_registers(args_len: usize) -> Registers {
    Registers::from_slice([
        0xFFFF_0000,     // register 0
        0xFEFE_0000,     // register 1
        0,               // register 2
        0,               // register 3
        0,               // register 4
        0,               // register 5
        0,               // register 6
        0xFEFF_0000,     // register 7
        args_len as u64, // register 8
        0,               // register 9
        0,               // register 10
        0,               // register 11
        0,               // register 12
    ])
}
