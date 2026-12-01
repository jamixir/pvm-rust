// The C interface (include/pvm.h), called through the same functions the .so exports
use pvm_core::core::{Memory, Permission};
use pvm_core::encoding::encode_program;
use pvm_core::ffi::*;
use pvm_core::vm::instructions::opcodes::{ECALLI, LOAD_IMM, STORE_U8, TRAP};
use pvm_core::Vm;
use std::ptr::{null, null_mut};

// ecalli 0; trap
fn host_then_trap() -> Vec<u8> {
    encode_program(&[ECALLI, 0, TRAP], &[0b101], &[], 1)
}

// load_imm r0 7; store_u8 r0 0x20000; trap
fn store_then_trap() -> Vec<u8> {
    encode_program(
        &[LOAD_IMM, 0, 7, STORE_U8, 0, 0, 0, 2, TRAP],
        &[0b0000_1001, 0b1],
        &[],
        1,
    )
}

fn new(blob: &[u8], pc: u64) -> *mut Vm {
    let mut vm = null_mut();
    assert_eq!(
        unsafe { pvm_new(blob.as_ptr(), blob.len() as u64, pc, &mut vm) },
        PVM_OK
    );
    vm
}

fn run(vm: *mut Vm) -> (u32, u64) {
    let (mut reason, mut arg) = (u32::MAX, u64::MAX);
    assert_eq!(unsafe { pvm_run(vm, &mut reason, &mut arg) }, PVM_OK);
    (reason, arg)
}

fn gas(vm: *mut Vm) -> u64 {
    let mut gas = 0;
    assert_eq!(unsafe { pvm_gas_get(vm, &mut gas) }, PVM_OK);
    gas
}

fn set_gas(vm: *mut Vm, gas: u64) {
    assert_eq!(unsafe { pvm_gas_set(vm, gas) }, PVM_OK);
}

fn pc(vm: *mut Vm) -> u64 {
    let mut pc = u64::MAX;
    assert_eq!(unsafe { pvm_pc_get(vm, &mut pc) }, PVM_OK);
    pc
}

fn next_pc(vm: *mut Vm) -> u64 {
    let mut next = 0;
    assert_eq!(unsafe { pvm_next_pc(vm, &mut next) }, PVM_OK);
    next
}

fn registers(vm: *mut Vm) -> [u64; 13] {
    let mut regs = [u64::MAX; 13];
    assert_eq!(unsafe { pvm_registers_get(vm, &mut regs) }, PVM_OK);
    regs
}

fn set_access(vm: *mut Vm, page: u64, count: u64, mode: u32) -> PvmStatus {
    unsafe { pvm_set_access(vm, page, count, mode) }
}

fn read(vm: *mut Vm, addr: u64, buf: &mut [u8]) -> PvmStatus {
    unsafe { pvm_read(vm, addr, buf.as_mut_ptr(), buf.len() as u64) }
}

fn write(vm: *mut Vm, addr: u64, buf: &[u8]) -> PvmStatus {
    unsafe { pvm_write(vm, addr, buf.as_ptr(), buf.len() as u64) }
}

// Formula (A.2) v0.8.0: v_blob and v_inst
#[test]
fn new_checks_the_blob_and_the_entry_pc() {
    let vm = new(&host_then_trap(), 0);
    assert_eq!((registers(vm), gas(vm), pc(vm)), ([0; 13], 0, 0));
    unsafe { pvm_free(vm) };

    let sentinel = std::ptr::dangling_mut::<Vm>();
    for (blob, pc) in [
        (vec![0xFF; 3], 0),
        (vec![], 0),
        (host_then_trap(), 1),
        (host_then_trap(), 3),
    ] {
        let mut out = sentinel;
        assert_eq!(
            unsafe { pvm_new(blob.as_ptr(), blob.len() as u64, pc, &mut out) },
            PVM_INVALID_PROGRAM
        );
        assert_eq!(out, sentinel);
    }
    let mut out = sentinel;
    assert_eq!(unsafe { pvm_new(null(), 3, 0, &mut out) }, PVM_ERR_BAD_ARG);
    assert_eq!(
        unsafe { pvm_new(null(), 0, 0, &mut out) },
        PVM_INVALID_PROGRAM
    );
    assert_eq!(out, sentinel);
}

// Formula (A.38) v0.8.0: Psi stops on the ecalli, the host moves pc. GP #588: halt and panic recharge
#[test]
fn host_call_resumes_without_charging_the_block_twice() {
    let vm = new(&host_then_trap(), 0);
    set_gas(vm, 1000);
    assert_eq!(run(vm), (PVM_EXIT_HOST, 0));
    assert_eq!((pc(vm), next_pc(vm)), (0, 2));
    let after_host = gas(vm);
    assert!(after_host < 1000);

    set_gas(vm, gas(vm));
    assert_eq!(unsafe { pvm_pc_set(vm, 2) }, PVM_OK);
    assert_eq!(run(vm), (PVM_EXIT_PANIC, 0));
    assert_eq!((pc(vm), gas(vm)), (0, after_host));

    set_gas(vm, 1000);
    assert_eq!(run(vm), (PVM_EXIT_HOST, 0));
    assert_eq!(gas(vm), after_host);
    unsafe { pvm_free(vm) };
}

#[test]
fn a_host_call_that_does_not_continue_leaves_pc_on_the_ecalli() {
    let vm = new(&host_then_trap(), 0);
    set_gas(vm, 1000);
    run(vm);
    assert_eq!(pc(vm), 0);
    assert_eq!(pc(vm), 0);
    unsafe { pvm_free(vm) };
}

// Formula (A.1) v0.8.0: a fault is resumed after the host fixes ram
#[test]
fn fault_then_resume_after_mapping_the_page() {
    let vm = new(&store_then_trap(), 0);
    set_gas(vm, 1000);
    assert_eq!(run(vm), (PVM_EXIT_FAULT, 0x20000));
    assert_eq!(pc(vm), 3);
    assert_eq!(registers(vm)[0], 7);
    let after_fault = gas(vm);
    assert!(after_fault < 1000);

    assert_eq!(set_access(vm, 0x20, 1, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(run(vm), (PVM_EXIT_PANIC, 0));
    assert_eq!(gas(vm), after_fault);
    let mut byte = [0];
    assert_eq!(read(vm, 0x20000, &mut byte), PVM_OK);
    assert_eq!(byte, [7]);
    unsafe { pvm_free(vm) };
}

// Formula (A.1) v0.8.0: out of gas is resumed after the host adds gas
#[test]
fn out_of_gas_then_resume_after_adding_gas() {
    let vm = new(&host_then_trap(), 0);
    assert_eq!(run(vm), (PVM_EXIT_OOG, 0));
    assert_eq!((pc(vm), gas(vm)), (0, 0));
    set_gas(vm, 1000);
    assert_eq!(run(vm), (PVM_EXIT_HOST, 0));

    let fresh = new(&host_then_trap(), 0);
    set_gas(fresh, 1000);
    run(fresh);
    assert_eq!(gas(vm), gas(fresh));
    unsafe { pvm_free(vm) };
    unsafe { pvm_free(fresh) };
}

#[test]
fn registers_round_trip() {
    let vm = new(&host_then_trap(), 0);
    let regs: [u64; 13] = std::array::from_fn(|i| (i as u64 + 1) * 0x0101_0101_0101);
    assert_eq!(unsafe { pvm_registers_set(vm, &regs) }, PVM_OK);
    assert_eq!(registers(vm), regs);
    assert_eq!(unsafe { pvm_registers_set(vm, null()) }, PVM_ERR_BAD_ARG);
    assert_eq!(
        unsafe { pvm_registers_get(vm, null_mut()) },
        PVM_ERR_BAD_ARG
    );
    assert_eq!(registers(vm), regs);
    unsafe { pvm_free(vm) };
}

#[test]
fn ram_access_modes() {
    let vm = new(&host_then_trap(), 0);
    let mut buf = [0u8; 4];
    assert_eq!(set_access(vm, 16, 1, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(write(vm, 0x10000, &[1, 2, 3, 4]), PVM_OK);
    assert_eq!(read(vm, 0x10000, &mut buf), PVM_OK);
    assert_eq!(buf, [1, 2, 3, 4]);

    assert_eq!(set_access(vm, 16, 1, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(write(vm, 0x10000, &[9; 4]), PVM_INACCESSIBLE);
    assert_eq!(read(vm, 0x10000, &mut buf), PVM_OK);
    assert_eq!(buf, [1, 2, 3, 4]);

    assert_eq!(set_access(vm, 16, 1, PVM_ACCESS_NONE), PVM_OK);
    assert_eq!(write(vm, 0x10000, &[9; 4]), PVM_INACCESSIBLE);
    assert_eq!(read(vm, 0x10000, &mut buf), PVM_INACCESSIBLE);

    // Formula (A.9) v0.8.0: below 2^16 is never accessible
    assert_eq!(set_access(vm, 0, 16, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(write(vm, 0xFFFE, &[0; 1]), PVM_INACCESSIBLE);
    assert_eq!(read(vm, 0, &mut buf), PVM_INACCESSIBLE);

    // A span whose second page is inaccessible
    assert_eq!(set_access(vm, 16, 1, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(write(vm, 0x10FFE, &[0; 4]), PVM_INACCESSIBLE);
    assert_eq!(read(vm, 0x10FFE, &mut buf), PVM_INACCESSIBLE);
    unsafe { pvm_free(vm) };
}

#[test]
fn check_access_copies_nothing_and_null_buffers_are_misuse() {
    let vm = new(&host_then_trap(), 0);
    assert_eq!(set_access(vm, 16, 1, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(write(vm, 0x10000, &[5; 8]), PVM_OK);
    let check = |addr, len, mode| unsafe { pvm_check_access(vm, addr, len, mode) };
    assert_eq!(check(0x10000, 8, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(check(0x10000, 8, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(check(0x11000, 8, PVM_ACCESS_READ), PVM_INACCESSIBLE);
    assert_eq!(check(0x10FFC, 8, PVM_ACCESS_READ), PVM_INACCESSIBLE);
    assert_eq!(set_access(vm, 16, 1, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(check(0x10000, 8, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(check(0x10000, 8, PVM_ACCESS_READ_WRITE), PVM_INACCESSIBLE);
    assert_eq!(check(0x10000, 0, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(check(0x10000, 8, PVM_ACCESS_NONE), PVM_ERR_BAD_ARG);
    assert_eq!(check(0x10000, 8, 2), PVM_ERR_BAD_ARG);
    assert_eq!(
        unsafe { pvm_check_access(null(), 0x10000, 8, PVM_ACCESS_READ) },
        PVM_ERR_BAD_ARG
    );
    assert_eq!(
        unsafe { pvm_read(vm, 0x10000, null_mut(), 8) },
        PVM_ERR_BAD_ARG
    );
    assert_eq!(
        unsafe { pvm_write(vm, 0x10000, null(), 8) },
        PVM_ERR_BAD_ARG
    );
    assert_eq!(unsafe { pvm_read(vm, 0x10000, null_mut(), 0) }, PVM_OK);
    let mut buf = [0u8; 8];
    assert_eq!(read(vm, 0x10000, &mut buf), PVM_OK);
    assert_eq!(buf, [5; 8]);
    unsafe { pvm_free(vm) };
}

// An empty range is always accessible, whatever the address
#[test]
fn zero_length_above_2_32_is_ok() {
    let vm = new(&host_then_trap(), 0);
    assert_eq!(read(vm, 1 << 40, &mut []), PVM_OK);
    assert_eq!(write(vm, 1 << 40, &[]), PVM_OK);
    assert_eq!(pc(vm), 0);
    unsafe { pvm_free(vm) };
    assert_eq!(Memory::test_memory(1).read(1 << 40, 0), Ok(&[][..]));
    assert_eq!(Memory::test_memory(1).write(1 << 40, &[]), Ok(()));
}

#[test]
fn set_access_range_and_mode() {
    let vm = new(&host_then_trap(), 0);
    assert_eq!(set_access(vm, (1 << 20) - 4, 4, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(
        set_access(vm, (1 << 20) - 4, 5, PVM_ACCESS_READ),
        PVM_ERR_BAD_ARG
    );
    assert_eq!(
        set_access(vm, u64::MAX, 2, PVM_ACCESS_READ),
        PVM_ERR_BAD_ARG
    );
    assert_eq!(set_access(vm, 16, 1, 2), PVM_ERR_BAD_ARG);
    assert_eq!(set_access(vm, 16, 1, 4), PVM_ERR_BAD_ARG);
    unsafe { pvm_free(vm) };
}

#[test]
#[should_panic]
fn memory_set_access_past_the_table_panics() {
    Memory::builder()
        .build()
        .set_access(1 << 33, 4096, Permission::ReadWrite);
}

// pages host call v0.8.0: zeroes whatever the access
#[test]
fn zero_keeps_access_and_ignores_it() {
    let vm = new(&host_then_trap(), 0);
    let mut buf = [0xFFu8; 4];
    assert_eq!(set_access(vm, 16, 2, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(write(vm, 0x10FFE, &[1, 2, 3, 4]), PVM_OK);
    assert_eq!(set_access(vm, 16, 2, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(unsafe { pvm_zero(vm, 16, 2) }, PVM_OK);
    assert_eq!(read(vm, 0x10FFE, &mut buf), PVM_OK);
    assert_eq!(buf, [0; 4]);
    assert_eq!(write(vm, 0x10000, &[1]), PVM_INACCESSIBLE);

    assert_eq!(set_access(vm, 32, 1, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(write(vm, 0x20000, &[7; 4]), PVM_OK);
    assert_eq!(set_access(vm, 32, 1, PVM_ACCESS_NONE), PVM_OK);
    assert_eq!(unsafe { pvm_zero(vm, 32, 1) }, PVM_OK);
    assert_eq!(read(vm, 0x20000, &mut buf), PVM_INACCESSIBLE);
    assert_eq!(set_access(vm, 32, 1, PVM_ACCESS_READ), PVM_OK);
    buf = [0xFF; 4];
    assert_eq!(read(vm, 0x20000, &mut buf), PVM_OK);
    assert_eq!(buf, [0; 4]);

    assert_eq!(unsafe { pvm_zero(vm, 1 << 20, 1) }, PVM_ERR_BAD_ARG);
    assert_eq!(unsafe { pvm_zero(vm, u64::MAX, 2) }, PVM_ERR_BAD_ARG);
    unsafe { pvm_free(vm) };
}

#[test]
fn null_handle_is_bad_arg() {
    let (mut regs, mut word, mut reason, mut buf) = ([0u64; 13], 0u64, 0u32, [0u8; 1]);
    let (vm, cvm) = (null_mut::<Vm>(), null::<Vm>());
    let blob = host_then_trap();
    unsafe {
        assert_eq!(
            pvm_new(blob.as_ptr(), blob.len() as u64, 0, null_mut()),
            PVM_ERR_BAD_ARG
        );
        assert_eq!(pvm_run(vm, &mut reason, &mut word), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_registers_get(cvm, &mut regs), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_registers_set(vm, &regs), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_gas_get(cvm, &mut word), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_gas_set(vm, 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_pc_get(cvm, &mut word), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_pc_set(vm, 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_next_pc(cvm, &mut word), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_read(cvm, 0x10000, buf.as_mut_ptr(), 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_write(vm, 0x10000, buf.as_ptr(), 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_set_access(vm, 16, 1, PVM_ACCESS_READ), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_zero(vm, 16, 1), PVM_ERR_BAD_ARG);
        pvm_free(vm);

        // A NULL out parameter is also bad, and run does not start
        let real = new(&blob, 0);
        assert_eq!(pvm_run(real, null_mut(), &mut word), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_run(real, &mut reason, null_mut()), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_gas_get(real, null_mut()), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_pc_get(real, null_mut()), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_next_pc(real, null_mut()), PVM_ERR_BAD_ARG);
        pvm_free(real);
    }
}

#[test]
fn next_pc_saturates() {
    let vm = new(&host_then_trap(), 0);
    assert_eq!(unsafe { pvm_pc_set(vm, u64::MAX) }, PVM_OK);
    assert_eq!(next_pc(vm), u64::MAX);
    set_gas(vm, 1000);
    assert_eq!(run(vm), (PVM_EXIT_PANIC, 0));
    unsafe { pvm_free(vm) };
}

#[test]
fn a_handle_moves_between_threads() {
    let vm = new(&host_then_trap(), 0) as usize;
    let result = std::thread::spawn(move || {
        set_gas(vm as *mut Vm, 1000);
        run(vm as *mut Vm)
    })
    .join()
    .unwrap();
    assert_eq!(result, (PVM_EXIT_HOST, 0));
    unsafe { pvm_free(vm as *mut Vm) };
}
