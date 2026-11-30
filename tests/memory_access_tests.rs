// GP v0.8.0 (A.9): ram access exceptions
use pvm_core::core::{Memory, MemoryError, Permission};
use pvm_core::vm::test_builder::VmTestBuilder;

// Page 0x20000 readable and writable, page 0x21000 as given
fn two_pages(second: Permission) -> Memory {
    let mut builder = Memory::builder();
    builder.set_access(0x20000, 0x1000, Permission::ReadWrite);
    builder.set_access(0x21000, 0x1000, second);
    builder.build()
}

#[test]
fn access_spanning_two_pages_faults_on_the_lowest_inaccessible_page() {
    assert_eq!(two_pages(Permission::None).read(0x20FFE, 4), Err(MemoryError::Fault { page_addr: 0x21000 }));
    assert_eq!(two_pages(Permission::Read).write(0x20FFE, &[0; 4]), Err(MemoryError::Fault { page_addr: 0x21000 }));
}

#[test]
fn instructions_index_ram_mod_2_32() {
    let mut vm = VmTestBuilder::new(vec![0], &[0b1]).with_memory(two_pages(Permission::None)).build();
    assert_eq!(vm.read_memory(0x1_0002_0000, 1), Ok(&[0u8][..]));
    assert_eq!(vm.write_memory(0x1_0002_0000, &[1]), pvm_core::InstructionResult::Continue);
}

#[test]
fn access_wrapping_past_2_32_panics() {
    // The top page is readable, so the lowest inaccessible index is 2^32, which is 0 mod 2^32
    let mut builder = Memory::builder();
    builder.set_access(0xFFFF_F000, 0x1000, Permission::Read);
    assert_eq!(builder.build().read(0xFFFF_FFFE, 4), Err(MemoryError::Panic));
}
