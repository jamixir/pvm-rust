/* Calls every function in include/pvm.h through the .so, so the header and the Rust signatures
 * must agree. Not part of cargo test:
 * cc -std=c11 -Wall -Wextra -Werror -Iinclude tests/ffi_smoke.c -Ltarget/debug -lpvm_core -o target/ffi_smoke
 * LD_LIBRARY_PATH=target/debug target/ffi_smoke */
#include <stdio.h>
#include <string.h>
#include "pvm.h"

/* Exits no program here reaches: pin the values src/ffi.rs uses */
_Static_assert(PVM_EXIT_HALT == 0 && PVM_EXIT_FAULT == 3 && PVM_ERR_INTERNAL == -2, "pvm.h values");

#define CHECK(c) do { if (!(c)) { printf("failed line %d: %s\n", __LINE__, #c); return 1; } } while (0)

int main(void) {
    /* deblob of "ecalli 0; trap": no jump table, z 1, code length 3, code, bitmask 0b101 */
    const uint8_t blob[] = {0, 1, 3, 10, 0, 0, 0x05};
    const uint8_t garbage[] = {0xFF, 0xFF, 0xFF};
    pvm_t *vm = NULL, *bad = NULL;
    uint32_t reason = 99;
    uint64_t arg = 99, word = 0, regs[13], back[13];
    uint8_t buf[4] = {1, 2, 3, 4}, out[4];

    CHECK(pvm_new(garbage, sizeof garbage, 0, &bad) == PVM_INVALID_PROGRAM && bad == NULL);
    CHECK(pvm_new(blob, sizeof blob, 0, &vm) == PVM_OK && vm != NULL);

    CHECK(pvm_gas_set(vm, 1000) == PVM_OK);
    CHECK(pvm_run(vm, &reason, &arg) == PVM_OK && reason == PVM_EXIT_HOST && arg == 0);
    CHECK(pvm_pc_get(vm) == 0);
    word = pvm_gas_get(vm);
    CHECK(word > 0 && word < 1000);
    pvm_registers_get(vm, regs);
    CHECK(pvm_host_return(vm, word, regs) == PVM_OK && pvm_pc_get(vm) == 2);
    CHECK(pvm_run(vm, &reason, &arg) == PVM_OK && reason == PVM_EXIT_PANIC && arg == 0);
    CHECK(pvm_pc_get(vm) == 0);

    for (int i = 0; i < 13; i++) regs[i] = 0x1000000000ull * (uint64_t)(i + 1) + 7;
    CHECK(pvm_registers_set(vm, regs) == PVM_OK);
    pvm_registers_get(vm, back);
    CHECK(memcmp(regs, back, sizeof regs) == 0);

    CHECK(pvm_set_access(vm, 16, 1, PVM_ACCESS_READ_WRITE) == PVM_OK);
    CHECK(pvm_write(vm, 0x10002, buf, sizeof buf) == PVM_OK);
    CHECK(pvm_read(vm, 0x10002, out, sizeof out) == PVM_OK && memcmp(buf, out, sizeof buf) == 0);
    CHECK(pvm_set_access(vm, 16, 1, PVM_ACCESS_READ) == PVM_OK);
    CHECK(pvm_write(vm, 0x10002, buf, sizeof buf) == PVM_INACCESSIBLE);
    CHECK(pvm_zero(vm, 16, 1) == PVM_OK);
    CHECK(pvm_read(vm, 0x10002, out, sizeof out) == PVM_OK && out[0] == 0 && out[3] == 0);
    CHECK(pvm_set_access(vm, 16, 1, PVM_ACCESS_NONE) == PVM_OK);
    CHECK(pvm_check_access(vm, 0x10002, sizeof out, PVM_ACCESS_READ) == PVM_INACCESSIBLE);
    CHECK(pvm_read(vm, 0x10002, NULL, sizeof out) == PVM_ERR_BAD_ARG);
    CHECK(pvm_set_access(vm, 16, 1, 2) == PVM_ERR_BAD_ARG);

    CHECK(pvm_gas_get(NULL) == 0);
    CHECK(pvm_run(NULL, &reason, &arg) == PVM_ERR_BAD_ARG);
    pvm_free(vm);

    /* Y: metadata E(|m|)=2 m, E3(|o|)=0 E3(|w|)=0 E2(z)=0 E3(s)=0 E4(|c|)=7, then the blob above;
       args "ab" */
    const uint8_t standard[] = {2, 0xAA, 0xBB, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0,
                                0, 1, 3, 10, 0, 0, 0x05};
    const uint8_t long_metadata[] = {5, 0, 0};
    const uint8_t args[] = {'a', 'b'};
    CHECK(pvm_new_standard(long_metadata, sizeof long_metadata, NULL, 0, 0, 1000, &bad) == PVM_INVALID_PROGRAM);
    CHECK(pvm_new_standard(standard, sizeof standard, args, sizeof args, 0, 1000, &vm) == PVM_OK);
    pvm_registers_get(vm, back);
    CHECK(back[7] == 0xFEFF0000ull && back[8] == 2);
    CHECK(pvm_read(vm, 0xFEFF0000ull, out, 2) == PVM_OK && out[0] == 'a' && out[1] == 'b');
    CHECK(pvm_new_standard(standard, sizeof standard - 1, NULL, 0, 0, 1000, &bad) == PVM_INVALID_PROGRAM);
    pvm_free(vm);

    CHECK(pvm_new(blob, sizeof blob, 0, &vm) == PVM_OK);
    CHECK(pvm_run(vm, &reason, &arg) == PVM_OK && reason == PVM_EXIT_OOG && arg == 0);
    pvm_free(vm);
    pvm_free(NULL);
    printf("ok\n");
    return 0;
}
