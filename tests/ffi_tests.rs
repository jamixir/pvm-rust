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
    unsafe { pvm_gas_get(vm) }
}

fn set_gas(vm: *mut Vm, gas: u64) {
    assert_eq!(unsafe { pvm_gas_set(vm, gas) }, PVM_OK);
}

fn pc(vm: *mut Vm) -> u64 {
    unsafe { pvm_pc_get(vm) }
}

fn registers(vm: *mut Vm) -> [u64; 13] {
    let mut regs = [u64::MAX; 13];
    unsafe { pvm_registers_get(vm, &mut regs) };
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

// Formula (A.2) v0.8.1: v_blob and v_inst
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

// Formula (A.38) v0.8.1: Psi stops on the ecalli, the host moves pc. GP #588: halt and panic recharge
#[test]
fn host_call_resumes_without_charging_the_block_twice() {
    let vm = new(&host_then_trap(), 0);
    set_gas(vm, 1000);
    assert_eq!(run(vm), (PVM_EXIT_HOST, 0));
    assert_eq!(pc(vm), 0);
    let after_host = gas(vm);
    assert!(after_host < 1000);

    let regs = [5; 13];
    assert_eq!(unsafe { pvm_host_return(vm, after_host, &regs) }, PVM_OK);
    assert_eq!((pc(vm), gas(vm), registers(vm)), (2, after_host, regs));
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

// Formula (A.1) v0.8.1: a fault is resumed after the host fixes ram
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

// Formula (A.1) v0.8.1: out of gas is resumed after the host adds gas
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
    unsafe { pvm_registers_get(vm, null_mut()) };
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

    // Formula (A.9) v0.8.1: below 2^16 is never accessible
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

// pages host call v0.8.1: zeroes whatever the access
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
    let (mut regs, mut word, mut reason, mut buf) = ([9u64; 13], 0u64, 0u32, [0u8; 1]);
    let (vm, cvm) = (null_mut::<Vm>(), null::<Vm>());
    let blob = host_then_trap();
    unsafe {
        assert_eq!(
            pvm_new(blob.as_ptr(), blob.len() as u64, 0, null_mut()),
            PVM_ERR_BAD_ARG
        );
        assert_eq!(pvm_run(vm, &mut reason, &mut word), PVM_ERR_BAD_ARG);
        pvm_registers_get(cvm, &mut regs);
        assert_eq!(regs, [9; 13]);
        assert_eq!(pvm_registers_set(vm, &regs), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_gas_get(cvm), 0);
        assert_eq!(pvm_gas_set(vm, 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_pc_get(cvm), 0);
        assert_eq!(pvm_host_return(vm, 1, &regs), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_read(cvm, 0x10000, buf.as_mut_ptr(), 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_write(vm, 0x10000, buf.as_ptr(), 1), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_set_access(vm, 16, 1, PVM_ACCESS_READ), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_zero(vm, 16, 1), PVM_ERR_BAD_ARG);
        pvm_free(vm);

        // A NULL out parameter is also bad, and run does not start
        let real = new(&blob, 0);
        assert_eq!(pvm_run(real, null_mut(), &mut word), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_run(real, &mut reason, null_mut()), PVM_ERR_BAD_ARG);
        assert_eq!(pvm_host_return(real, 1, null()), PVM_ERR_BAD_ARG);
        pvm_free(real);
    }
}

// Formula (A.38) v0.8.1: host_return needs pc on an ecalli
#[test]
fn host_return_needs_pc_on_an_ecalli() {
    let vm = new(&store_then_trap(), 0);
    set_gas(vm, 1000);
    let before = registers(vm);
    assert_eq!(unsafe { pvm_host_return(vm, 5, &[1; 13]) }, PVM_ERR_BAD_ARG);
    assert_eq!((pc(vm), gas(vm), registers(vm)), (0, 1000, before));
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

// A JAM blob of Y (A.42) with no metadata: E(↕[]) = [0]
fn standard(o: &[u8], w: &[u8], z: u16, s: u32, c: &[u8]) -> Vec<u8> {
    [&[0][..], &segments(o, w, z, s, c)].concat()
}

// E3(|o|) E3(|w|) E2(z) E3(s) o w E4(|c|) c, what follows the metadata in a JAM blob (A.42)
fn segments(o: &[u8], w: &[u8], z: u16, s: u32, c: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend(&(o.len() as u32).to_le_bytes()[..3]);
    p.extend(&(w.len() as u32).to_le_bytes()[..3]);
    p.extend(z.to_le_bytes());
    p.extend(&s.to_le_bytes()[..3]);
    p.extend(o);
    p.extend(w);
    p.extend((c.len() as u32).to_le_bytes());
    p.extend(c);
    p
}

fn new_standard(blob: &[u8], args: &[u8], pc: u64, gas: u64) -> (PvmStatus, *mut Vm) {
    let mut vm = null_mut();
    let status = unsafe {
        pvm_new_standard(
            blob.as_ptr(),
            blob.len() as u64,
            args.as_ptr(),
            args.len() as u64,
            pc,
            gas,
            &mut vm,
        )
    };
    (status, vm)
}

fn access(vm: *mut Vm, addr: u64, len: u64, mode: u32) -> PvmStatus {
    unsafe { pvm_check_access(vm, addr, len, mode) }
}

#[test]
fn new_standard_lays_out_y() {
    const ZZ: u64 = 1 << 16;
    const ZI: u64 = 1 << 24;
    const TOP: u64 = 1 << 32;
    let (o, w, args) = ([1u8, 2, 3], [4u8, 5], [9u8, 8, 7, 6]);
    let blob = standard(&o, &w, 1, 4097, &host_then_trap());
    let (status, vm) = new_standard(&blob, &args, 0, 500);
    assert_eq!(status, PVM_OK);

    let r = registers(vm);
    assert_eq!(r[0], TOP - ZZ);
    assert_eq!(r[1], TOP - 2 * ZZ - ZI);
    assert_eq!(r[7], TOP - ZZ - ZI);
    assert_eq!(r[8], args.len() as u64);
    assert!([2, 3, 4, 5, 6, 9, 10, 11, 12].iter().all(|&i| r[i] == 0));
    assert_eq!((gas(vm), pc(vm)), (500, 0));

    // ro: o at Z_Z, read-only up to the page end
    let mut buf = [0u8; 3];
    assert_eq!(read(vm, ZZ, &mut buf), PVM_OK);
    assert_eq!(buf, o);
    assert_eq!(access(vm, ZZ, 4096, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(access(vm, ZZ, 1, PVM_ACCESS_READ_WRITE), PVM_INACCESSIBLE);
    assert_eq!(access(vm, ZZ + 4096, 1, PVM_ACCESS_READ), PVM_INACCESSIBLE);
    // rw: w at 2 Z_Z + rnq(|o|), writable for rnp(|w|) + z pages
    let rw = 3 * ZZ;
    let mut buf = [0u8; 2];
    assert_eq!(read(vm, rw, &mut buf), PVM_OK);
    assert_eq!(buf, w);
    assert_eq!(access(vm, rw, 2 * 4096, PVM_ACCESS_READ_WRITE), PVM_OK);
    assert_eq!(
        access(vm, rw + 2 * 4096, 1, PVM_ACCESS_READ),
        PVM_INACCESSIBLE
    );
    // stack: rnp(s) = 2 pages, writable, ending at 2^32 - 2 Z_Z - Z_I
    let stack_end = TOP - 2 * ZZ - ZI;
    assert_eq!(
        access(vm, stack_end - 2 * 4096, 2 * 4096, PVM_ACCESS_READ_WRITE),
        PVM_OK
    );
    assert_eq!(
        access(vm, stack_end - 2 * 4096 - 1, 1, PVM_ACCESS_READ),
        PVM_INACCESSIBLE
    );
    assert_eq!(access(vm, stack_end, 1, PVM_ACCESS_READ), PVM_INACCESSIBLE);
    // args at 2^32 - Z_Z - Z_I, read-only, one page
    let mut buf = [0u8; 4];
    assert_eq!(read(vm, TOP - ZZ - ZI, &mut buf), PVM_OK);
    assert_eq!(buf, args);
    assert_eq!(access(vm, TOP - ZZ - ZI, 4096, PVM_ACCESS_READ), PVM_OK);
    assert_eq!(
        access(vm, TOP - ZZ - ZI, 1, PVM_ACCESS_READ_WRITE),
        PVM_INACCESSIBLE
    );
    assert_eq!(
        access(vm, TOP - ZZ - ZI + 4096, 1, PVM_ACCESS_READ),
        PVM_INACCESSIBLE
    );

    // and it runs: ecalli 0
    assert_eq!(run(vm), (PVM_EXIT_HOST, 0));
    unsafe { pvm_free(vm) };
}

#[test]
fn new_standard_rejects_what_y_rejects() {
    let blob = standard(&[], &[], 0, 0, &host_then_trap());
    let mut trailing = blob.clone();
    trailing.push(0);
    assert_eq!(new_standard(&trailing, &[], 0, 1).0, PVM_INVALID_PROGRAM);
    assert_eq!(
        new_standard(&blob[..blob.len() - 1], &[], 0, 1).0,
        PVM_INVALID_PROGRAM
    );
    // pc inside an instruction
    assert_eq!(new_standard(&blob, &[], 1, 1).0, PVM_INVALID_PROGRAM);
    // |a| <= Z_I
    let big = vec![7u8; (1 << 24) + 1];
    let (status, vm) = new_standard(&blob, &big[..1 << 24], 0, 1);
    assert_eq!(status, PVM_OK);
    assert_eq!(registers(vm)[8], 1 << 24);
    unsafe { pvm_free(vm) };
    assert_eq!(new_standard(&blob, &big, 0, 1).0, PVM_INVALID_PROGRAM);
}

// Formula (A.42) v0.8.1: Y skips E(↕m) and drops m
#[test]
fn new_standard_skips_the_metadata() {
    let blob = [&[3, 0xAA, 0xBB, 0xCC][..], &segments(&[], &[], 0, 0, &host_then_trap())].concat();
    let (status, vm) = new_standard(&blob, &[], 0, 1000);
    assert_eq!(status, PVM_OK);
    assert_eq!(run(vm), (PVM_EXIT_HOST, 0));
    unsafe { pvm_free(vm) };
}

#[test]
fn new_standard_rejects_a_malformed_metadata_length() {
    let rest = segments(&[], &[], 0, 0, &host_then_trap());
    let len = rest.len() as u8;
    // m takes all of the rest, or runs past the end
    let all = [&[len][..], &rest].concat();
    let past_end = [&[len + 1][..], &rest].concat();
    // E(0) = [0] and E(3) = [3], so these long forms encode no natural
    let non_canonical = [&[0x80, 0][..], &rest].concat();
    let non_canonical_8 = [&[0xFF, 3, 0, 0, 0, 0, 0, 0, 0, 0xAA, 0xBB, 0xCC][..], &rest].concat();
    for blob in [vec![], all, past_end, non_canonical, non_canonical_8] {
        assert_eq!(new_standard(&blob, &[], 0, 1).0, PVM_INVALID_PROGRAM);
    }
}

#[test]
fn new_standard_null_arguments() {
    let blob = standard(&[], &[], 0, 0, &host_then_trap());
    let mut vm = null_mut();
    let call = |args: *const u8, args_len: u64, out: *mut *mut Vm| unsafe {
        pvm_new_standard(blob.as_ptr(), blob.len() as u64, args, args_len, 0, 1, out)
    };
    assert_eq!(call(null(), 0, &mut vm), PVM_OK);
    unsafe { pvm_free(vm) };
    let mut untouched = null_mut();
    assert_eq!(call(null(), 1, &mut untouched), PVM_ERR_BAD_ARG);
    assert!(untouched.is_null());
    assert_eq!(call(null(), 0, null_mut()), PVM_ERR_BAD_ARG);
    assert_eq!(
        unsafe { pvm_new_standard(null(), 5, null(), 0, 0, 1, &mut untouched) },
        PVM_ERR_BAD_ARG
    );
}
