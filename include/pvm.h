/* C interface to a PVM (Graypaper v0.8.1, appendix A).
 *
 * A pvm_t is one machine. It may move between threads, but calls on it must not overlap.
 * Free it as soon as you are done: it may hold a lot of address space.
 *
 * Statuses: 0 and up are results, below 0 is a caller or PVM bug. Out parameters are
 * written only on PVM_OK. A buffer may be NULL when its length is 0.
 *
 * The gas-charged flag lives inside the machine. Only pvm_new* and pvm_run change it;
 * halt and panic clear it. */
#ifndef PVM_H
#define PVM_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct pvm pvm_t;
typedef int32_t pvm_status;

#define PVM_OK               0
#define PVM_INACCESSIBLE     1   /* some byte is not readable or writable */
#define PVM_INVALID_PROGRAM  2   /* bad blob or start pc; size limits of GP #559 (v0.8.1) */
#define PVM_ERR_BAD_ARG     (-1) /* NULL pointer, bad mode or page range */
#define PVM_ERR_INTERNAL    (-2) /* PVM bug or out of memory; only pvm_free is allowed after it */

/* pvm_run exits */
#define PVM_EXIT_HALT  0
#define PVM_EXIT_PANIC 1
#define PVM_EXIT_OOG   2
#define PVM_EXIT_FAULT 3   /* arg: lowest faulting page address */
#define PVM_EXIT_HOST  4   /* arg: host call id */

/* page access */
#define PVM_ACCESS_NONE       0
#define PVM_ACCESS_READ       1
#define PVM_ACCESS_READ_WRITE 3

/* deblob (A.2). Starts with zero registers, no gas and no ram. */
pvm_status pvm_new(const uint8_t *blob, uint64_t len, uint64_t pc, pvm_t **out);

/* Y (A.41): lays out a standard program and its args, ready to run.
   The blob is a whole JAM blob (A.42), starting with metadata E(|m|) m, which is skipped.
   Invalid if that length is not a canonical natural or runs past the end, the blob has
   extra bytes, or args are over 2^24 bytes. */
pvm_status pvm_new_standard(const uint8_t *blob, uint64_t len, const uint8_t *args, uint64_t args_len,
                            uint64_t pc, uint64_t gas, pvm_t **out);

void       pvm_free(pvm_t *vm);   /* NULL does nothing */

/* Psi (A.1): runs until an exit. Halt and panic set pc to 0.
   A host call leaves pc on the ecalli. */
pvm_status pvm_run(pvm_t *vm, uint32_t *reason, uint64_t *arg);

/* Continue after a host call (A.38): sets gas and registers and steps past the ecalli.
   BAD_ARG if pc is not on an ecalli. */
pvm_status pvm_host_return(pvm_t *vm, uint64_t gas, const uint64_t regs[13]);

/* Getters return 0 for a NULL handle. */
uint64_t   pvm_gas_get(const pvm_t *vm);
uint64_t   pvm_pc_get(const pvm_t *vm);
void       pvm_registers_get(const pvm_t *vm, uint64_t out[13]);

pvm_status pvm_gas_set(pvm_t *vm, uint64_t gas);
pvm_status pvm_registers_set(pvm_t *vm, const uint64_t regs[13]);

/* All or nothing. Addresses do not wrap at 2^32. */
pvm_status pvm_read(const pvm_t *vm, uint64_t addr, uint8_t *buf, uint64_t len);
pvm_status pvm_write(pvm_t *vm, uint64_t addr, const uint8_t *buf, uint64_t len);
/* Is every byte readable (READ) or writable (READ_WRITE)? Copies nothing. */
pvm_status pvm_check_access(const pvm_t *vm, uint64_t addr, uint64_t len, uint32_t mode);

/* Whole pages. Addresses below 2^16 are never accessible. */
pvm_status pvm_set_access(pvm_t *vm, uint64_t page, uint64_t count, uint32_t mode); /* keeps contents */
pvm_status pvm_zero(pvm_t *vm, uint64_t page, uint64_t count);                      /* keeps access */

#ifdef __cplusplus
}
#endif
#endif
