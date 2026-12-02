#![allow(clippy::missing_safety_doc)] // the contract is include/pvm.h

// The C interface in include/pvm.h
use crate::core::consts::{MEMORY_SIZE, PAGE_SIZE};
use crate::core::{Memory, Permission, Registers};
use crate::encoding::deblob;
use crate::init::initialize_program;
use crate::vm::instructions::opcodes::ECALLI;
use crate::vm::tracer::Tracer;
use crate::vm::{ExecutionResult, Vm, VmContext, VmState};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::copy_nonoverlapping;
use std::slice;
use std::sync::Arc;

pub type PvmStatus = i32;

pub const PVM_OK: PvmStatus = 0;
pub const PVM_INACCESSIBLE: PvmStatus = 1;
pub const PVM_INVALID_PROGRAM: PvmStatus = 2;
pub const PVM_ERR_BAD_ARG: PvmStatus = -1;
pub const PVM_ERR_INTERNAL: PvmStatus = -2;

pub const PVM_EXIT_HALT: u32 = 0;
pub const PVM_EXIT_PANIC: u32 = 1;
pub const PVM_EXIT_OOG: u32 = 2;
pub const PVM_EXIT_FAULT: u32 = 3;
pub const PVM_EXIT_HOST: u32 = 4;

pub const PVM_ACCESS_NONE: u32 = 0;
pub const PVM_ACCESS_READ: u32 = 1;
pub const PVM_ACCESS_READ_WRITE: u32 = 3;

// A handle may move between threads
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Vm>();
};
// C passes u64, Rust indexes with usize
const _: () = assert!(usize::BITS == 64);

// A panic becomes PVM_ERR_INTERNAL, None becomes PVM_ERR_BAD_ARG
fn guard(f: impl FnOnce() -> Option<PvmStatus>) -> PvmStatus {
    catch_unwind(AssertUnwindSafe(f)).map_or(PVM_ERR_INTERNAL, |s| s.unwrap_or(PVM_ERR_BAD_ARG))
}

fn ram(vm: &Vm) -> &Memory {
    vm.memory.as_ref().expect("a handle always owns its ram")
}

fn ram_mut(vm: &mut Vm) -> &mut Memory {
    vm.memory.as_mut().expect("a handle always owns its ram")
}

// A page range as bytes, if it fits in ram
fn pages(page: u64, count: u64) -> Option<(usize, usize)> {
    let end = page.checked_add(count)?;
    (end <= (MEMORY_SIZE / PAGE_SIZE) as u64)
        .then(|| (page as usize * PAGE_SIZE, count as usize * PAGE_SIZE))
}

fn permission(mode: u32) -> Option<Permission> {
    match mode {
        PVM_ACCESS_NONE => Some(Permission::None),
        PVM_ACCESS_READ => Some(Permission::Read),
        PVM_ACCESS_READ_WRITE => Some(Permission::ReadWrite),
        _ => None,
    }
}

// A C buffer; NULL is fine when empty
unsafe fn bytes<'a>(p: *const u8, len: u64) -> Option<&'a [u8]> {
    match len {
        0 => Some(&[]),
        _ if p.is_null() => None,
        _ => Some(slice::from_raw_parts(p, len as usize)),
    }
}

// Formula (A.2) v0.8.0: deblob, then a machine
fn machine(code: &[u8], pc: u64, registers: Registers, gas: u64, ram: Memory) -> Option<Box<Vm>> {
    let pc = pc as usize;
    let mut context = deblob(code)
        .ok()
        .and_then(|d| VmContext::new(d.program, d.bitmask, d.jump_table, None).ok())
        .filter(|c| pc < c.program.len() && c.bitmask.is_set(pc))?;
    // After the checks, so a rejected blob writes no trace
    context.tracer = std::env::var("PVM_TRACE")
        .is_ok_and(|v| v == "true")
        .then(Tracer::new);
    let state = VmState::new(registers, pc, gas);
    Some(Box::new(Vm::new(Arc::new(context), state, Some(ram))))
}

fn publish(out: &mut *mut Vm, vm: Option<Box<Vm>>) -> PvmStatus {
    match vm {
        Some(vm) => {
            *out = Box::into_raw(vm);
            PVM_OK
        }
        None => PVM_INVALID_PROGRAM,
    }
}

// Zero registers, no gas, no ram
#[no_mangle]
pub unsafe extern "C" fn pvm_new(
    blob: *const u8,
    len: u64,
    pc: u64,
    out: *mut *mut Vm,
) -> PvmStatus {
    guard(|| {
        let out = out.as_mut()?;
        let blob = bytes(blob, len)?;
        let vm = machine(blob, pc, Registers::default(), 0, Memory::builder().build());
        Some(publish(out, vm))
    })
}

// Formula (A.41) v0.8.0: Y
#[no_mangle]
pub unsafe extern "C" fn pvm_new_standard(
    blob: *const u8,
    len: u64,
    args: *const u8,
    args_len: u64,
    pc: u64,
    gas: u64,
    out: *mut *mut Vm,
) -> PvmStatus {
    guard(|| {
        let out = out.as_mut()?;
        let blob = bytes(blob, len)?;
        let args = bytes(args, args_len)?;
        let vm = initialize_program(blob, args)
            .and_then(|(code, registers, ram)| machine(&code, pc, registers, gas, ram));
        Some(publish(out, vm))
    })
}

#[no_mangle]
pub unsafe extern "C" fn pvm_free(vm: *mut Vm) {
    if !vm.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(vm))));
    }
}

// Formula (A.1) v0.8.0: Psi
#[no_mangle]
pub unsafe extern "C" fn pvm_run(vm: *mut Vm, reason: *mut u32, arg: *mut u64) -> PvmStatus {
    guard(|| {
        let (vm, reason, arg) = (vm.as_mut()?, reason.as_mut()?, arg.as_mut()?);
        (*reason, *arg) = match vm.execute() {
            ExecutionResult::Halt => (PVM_EXIT_HALT, 0),
            ExecutionResult::Panic => (PVM_EXIT_PANIC, 0),
            ExecutionResult::OutOfGas => (PVM_EXIT_OOG, 0),
            ExecutionResult::Fault { page } => (PVM_EXIT_FAULT, page as u64),
            ExecutionResult::HostCall { call_id } => (PVM_EXIT_HOST, call_id),
        };
        Some(PVM_OK)
    })
}

// Getters give 0 for NULL
#[no_mangle]
pub unsafe extern "C" fn pvm_registers_get(vm: *const Vm, out: *mut [u64; 13]) {
    let _ = guard(|| {
        *out.as_mut()? = vm.as_ref()?.state.registers.data;
        Some(PVM_OK)
    });
}

// `in` is a Rust keyword
#[no_mangle]
pub unsafe extern "C" fn pvm_registers_set(vm: *mut Vm, regs: *const [u64; 13]) -> PvmStatus {
    guard(|| {
        let vm = vm.as_mut()?;
        vm.state.registers.data = *regs.as_ref()?;
        Some(PVM_OK)
    })
}

#[no_mangle]
pub unsafe extern "C" fn pvm_gas_get(vm: *const Vm) -> u64 {
    vm.as_ref()
        .map_or(0, |vm| vm.state.initial_gas.saturating_sub(vm.state.spent_gas))
}

// Formula (A.38) v0.8.0: keeps the gas-charged flag
#[no_mangle]
pub unsafe extern "C" fn pvm_gas_set(vm: *mut Vm, gas: u64) -> PvmStatus {
    guard(|| {
        let state = &mut vm.as_mut()?.state;
        state.initial_gas = gas;
        state.spent_gas = 0;
        Some(PVM_OK)
    })
}

#[no_mangle]
pub unsafe extern "C" fn pvm_pc_get(vm: *const Vm) -> u64 {
    vm.as_ref().map_or(0, |vm| vm.state.pc as u64)
}

// Formula (A.38) v0.8.0: continue after a host call
#[no_mangle]
pub unsafe extern "C" fn pvm_host_return(
    vm: *mut Vm,
    gas: u64,
    regs: *const [u64; 13],
) -> PvmStatus {
    guard(|| {
        let vm = vm.as_mut()?;
        let regs = *regs.as_ref()?;
        let pc = vm.state.pc;
        let on_ecalli = pc < vm.context.program.len()
            && vm.context.bitmask.is_set(pc)
            && vm.context.program[pc] == ECALLI;
        if !on_ecalli {
            return None;
        }
        vm.state.registers.data = regs;
        vm.state.initial_gas = gas;
        vm.state.spent_gas = 0;
        vm.state.pc = vm.context.bitmask.next_instruction(pc);
        Some(PVM_OK)
    })
}

// All or nothing, no wrap at 2^32
#[no_mangle]
pub unsafe extern "C" fn pvm_read(vm: *const Vm, addr: u64, buf: *mut u8, len: u64) -> PvmStatus {
    guard(|| {
        let vm = vm.as_ref()?;
        if len == 0 {
            return Some(PVM_OK);
        }
        if buf.is_null() {
            return None;
        }
        // read() checks len against ram before buf is touched
        let Ok(src) = ram(vm).read(addr as usize, len as usize) else {
            return Some(PVM_INACCESSIBLE);
        };
        copy_nonoverlapping(src.as_ptr(), buf, src.len());
        Some(PVM_OK)
    })
}

#[no_mangle]
pub unsafe extern "C" fn pvm_write(vm: *mut Vm, addr: u64, buf: *const u8, len: u64) -> PvmStatus {
    guard(|| {
        let ram = ram_mut(vm.as_mut()?);
        let (addr, len) = (addr as usize, len as usize);
        if len == 0 {
            return Some(PVM_OK);
        }
        if buf.is_null() {
            return None;
        }
        if !ram.check_access(addr, len, Permission::ReadWrite) {
            return Some(PVM_INACCESSIBLE);
        }
        ram.write(addr, slice::from_raw_parts(buf, len))
            .expect("access was checked");
        Some(PVM_OK)
    })
}

// Is every byte readable or writable
#[no_mangle]
pub unsafe extern "C" fn pvm_check_access(
    vm: *const Vm,
    addr: u64,
    len: u64,
    mode: u32,
) -> PvmStatus {
    guard(|| {
        let vm = vm.as_ref()?;
        let p = match permission(mode)? {
            Permission::None => return None,
            p => p,
        };
        if len == 0 || ram(vm).check_access(addr as usize, len as usize, p) {
            Some(PVM_OK)
        } else {
            Some(PVM_INACCESSIBLE)
        }
    })
}

// Keeps the contents
#[no_mangle]
pub unsafe extern "C" fn pvm_set_access(
    vm: *mut Vm,
    page: u64,
    count: u64,
    mode: u32,
) -> PvmStatus {
    guard(|| {
        let vm = vm.as_mut()?;
        let p = permission(mode)?;
        let (addr, len) = pages(page, count)?;
        ram_mut(vm).set_access(addr, len, p);
        Some(PVM_OK)
    })
}

// pages host call v0.8.0: zeroes, keeps the access
#[no_mangle]
pub unsafe extern "C" fn pvm_zero(vm: *mut Vm, page: u64, count: u64) -> PvmStatus {
    guard(|| {
        let vm = vm.as_mut()?;
        let (addr, len) = pages(page, count)?;
        ram_mut(vm).zero(addr, len);
        Some(PVM_OK)
    })
}
