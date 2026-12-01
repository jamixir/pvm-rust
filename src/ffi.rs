#![allow(clippy::missing_safety_doc)] // the contract is include/pvm.h

// C interface, see include/pvm.h. Every entry point runs under catch_unwind.
use crate::core::consts::{MEMORY_SIZE, PAGE_SIZE};
use crate::core::{Memory, Permission, Registers};
use crate::encoding::deblob;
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

// A handle may move between threads; calls on one handle never overlap
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Vm>();
};
// pc, addresses and lengths are u64 in C and usize here
const _: () = assert!(usize::BITS == 64);

// A Rust panic is PVM_ERR_INTERNAL, never a guest exit; None (a NULL or bad argument) is PVM_ERR_BAD_ARG
fn guard(f: impl FnOnce() -> Option<PvmStatus>) -> PvmStatus {
    catch_unwind(AssertUnwindSafe(f)).map_or(PVM_ERR_INTERNAL, |s| s.unwrap_or(PVM_ERR_BAD_ARG))
}

fn ram(vm: &Vm) -> &Memory {
    vm.memory.as_ref().expect("a handle always owns its ram")
}

fn ram_mut(vm: &mut Vm) -> &mut Memory {
    vm.memory.as_mut().expect("a handle always owns its ram")
}

// Pages page..page+count must lie in the 2^32 / Z_P pages of ram; returns bytes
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

// Formula (A.2) v0.8.0: deblob(p, ı): v_blob and v_inst.
// Zero registers, no gas, empty ram, gas-charged flag clear
#[no_mangle]
pub unsafe extern "C" fn pvm_new(
    blob: *const u8,
    len: u64,
    pc: u64,
    out: *mut *mut Vm,
) -> PvmStatus {
    guard(|| {
        let out = out.as_mut()?;
        let blob = match len {
            0 => &[][..],
            _ if blob.is_null() => return None,
            _ => slice::from_raw_parts(blob, len as usize),
        };
        let pc = pc as usize;
        let Some(mut context) = deblob(blob)
            .ok()
            .and_then(|d| VmContext::new(d.program, d.bitmask, d.jump_table, None).ok())
            .filter(|c| pc < c.program.len() && c.bitmask.is_set(pc))
        else {
            return Some(PVM_INVALID_PROGRAM);
        };
        // Set after the checks, so a rejected blob leaves no trace file
        context.tracer = std::env::var("PVM_TRACE")
            .is_ok_and(|v| v == "true")
            .then(Tracer::new);
        let state = VmState::new(Registers::default(), pc, 0);
        let vm = Vm::new(Arc::new(context), state, Some(Memory::builder().build()));
        *out = Box::into_raw(Box::new(vm));
        Some(PVM_OK)
    })
}

#[no_mangle]
pub unsafe extern "C" fn pvm_free(vm: *mut Vm) {
    if !vm.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(vm))));
    }
}

// Formula (A.1) v0.8.0: Psi. Formula (A.38) v0.8.0: Psi_H moves pc past the ecalli, not Psi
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

#[no_mangle]
pub unsafe extern "C" fn pvm_registers_get(vm: *const Vm, out: *mut [u64; 13]) -> PvmStatus {
    guard(|| {
        let vm = vm.as_ref()?;
        *out.as_mut()? = vm.state.registers.data;
        Some(PVM_OK)
    })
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
pub unsafe extern "C" fn pvm_gas_get(vm: *const Vm, out: *mut u64) -> PvmStatus {
    guard(|| {
        let state = &vm.as_ref()?.state;
        *out.as_mut()? = state.initial_gas.saturating_sub(state.spent_gas);
        Some(PVM_OK)
    })
}

// Formula (A.38) v0.8.0: Psi_H passes the gas-charged flag through, so it is kept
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
pub unsafe extern "C" fn pvm_pc_get(vm: *const Vm, out: *mut u64) -> PvmStatus {
    guard(|| {
        let vm = vm.as_ref()?;
        *out.as_mut()? = vm.state.pc as u64;
        Some(PVM_OK)
    })
}

// Any value; Psi panics on a pc that does not start an instruction
#[no_mangle]
pub unsafe extern "C" fn pvm_pc_set(vm: *mut Vm, pc: u64) -> PvmStatus {
    guard(|| {
        vm.as_mut()?.state.pc = pc as usize;
        Some(PVM_OK)
    })
}

// Formula (A.38) v0.8.0: pc + 1 + skip(pc), so hosts never decode instructions
#[no_mangle]
pub unsafe extern "C" fn pvm_next_pc(vm: *const Vm, out: *mut u64) -> PvmStatus {
    guard(|| {
        let vm = vm.as_ref()?;
        let pc = vm.state.pc;
        let next = pc.checked_add(1).map_or(usize::MAX, |p| {
            p.saturating_add(vm.context.bitmask.skip(pc))
        });
        *out.as_mut()? = next as u64;
        Some(PVM_OK)
    })
}

// Host access, no mod 2^32 wrap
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
        // The access check bounds len to ram before buf is used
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

// Is every byte of addr..addr+len readable (mode read) or writable (mode read_write)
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

// Pages, keeps their contents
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

// pages host call v0.8.0: zeroes whatever the access, and keeps it
#[no_mangle]
pub unsafe extern "C" fn pvm_zero(vm: *mut Vm, page: u64, count: u64) -> PvmStatus {
    guard(|| {
        let vm = vm.as_mut()?;
        let (addr, len) = pages(page, count)?;
        ram_mut(vm).zero(addr, len);
        Some(PVM_OK)
    })
}
