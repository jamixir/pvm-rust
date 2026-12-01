/* C interface to a PVM, Graypaper v0.8.0 appendix A.
 *
 * One pvm_t is one machine: program, registers, pc, gas, gas-charged flag and ram, from
 * pvm_new to pvm_free. A handle may move between threads; calls on one handle must never
 * overlap. Different handles are independent.
 *
 * Every call except pvm_free returns a pvm_status. >= 0 is a result. < 0 is interface misuse
 * or an internal error and is never a guest outcome. Out parameters are written only on PVM_OK.
 *
 * Gas-charged flag (A.10, A.11): part of the machine, not visible here. pvm_new clears it.
 * pvm_run updates it as Psi does and clears it on halt and panic (GP #588, v0.8.1: the next
 * run from pc 0 pays for its first block again). No other call touches it: pvm_gas_set,
 * pvm_pc_set, pvm_registers_set and the ram calls keep it. */
#ifndef PVM_H
#define PVM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct pvm pvm_t;
typedef int32_t pvm_status;

#define PVM_OK               0
#define PVM_INACCESSIBLE     1   /* pvm_read / pvm_write / pvm_check_access: some byte is not readable / writable */
#define PVM_INVALID_PROGRAM  2   /* pvm_new: deblob failed or pc does not start an instruction; deblob also
                                    applies the size limits of GP #559 (v0.8.1), including z <= 4 */
#define PVM_ERR_BAD_ARG     (-1) /* NULL pointer, bad mode, page range past 2^32 / 4096 */
#define PVM_ERR_INTERNAL    (-2) /* a bug or ram could not be mapped; then only pvm_free is valid */

/* pvm_run exit codes */
#define PVM_EXIT_HALT  0
#define PVM_EXIT_PANIC 1
#define PVM_EXIT_OOG   2
#define PVM_EXIT_FAULT 3   /* arg: address of the lowest inaccessible page */
#define PVM_EXIT_HOST  4   /* arg: host call id; pc stays on the ecalli */

/* page access modes */
#define PVM_ACCESS_NONE       0
#define PVM_ACCESS_READ       1
#define PVM_ACCESS_READ_WRITE 3

/* deblob(p, pc) (A.2). Zero registers, gas 0, empty ram, gas-charged flag clear. */
pvm_status pvm_new(const uint8_t *blob, uint64_t len, uint64_t pc, pvm_t **out);
void       pvm_free(pvm_t *vm);   /* NULL is a no-op; the handle is invalid afterwards */

/* Psi (A.1): runs to an exit. On halt and panic pc becomes 0. On a host call pc stays on the
   ecalli; the host moves it (Psi_H, A.38) with pvm_pc_set(vm, next_pc) only when the call
   continues. arg is 0 unless reason is PVM_EXIT_FAULT or PVM_EXIT_HOST. */
pvm_status pvm_run(pvm_t *vm, uint32_t *reason, uint64_t *arg);

pvm_status pvm_registers_get(const pvm_t *vm, uint64_t out[13]);
pvm_status pvm_registers_set(pvm_t *vm, const uint64_t in[13]);
pvm_status pvm_gas_get(const pvm_t *vm, uint64_t *out);
pvm_status pvm_gas_set(pvm_t *vm, uint64_t gas);       /* keeps the gas-charged flag */
pvm_status pvm_pc_get(const pvm_t *vm, uint64_t *out);
pvm_status pvm_pc_set(pvm_t *vm, uint64_t pc);         /* any value; a bad pc panics on run */
pvm_status pvm_next_pc(const pvm_t *vm, uint64_t *out); /* pc + 1 + skip(pc), saturating; defined
                                                           while pc is on an instruction, else unspecified */

/* Host access to ram, no mod 2^32 wrap. len 0 is always PVM_OK (buf may then be NULL). */
pvm_status pvm_read(const pvm_t *vm, uint64_t addr, uint8_t *buf, uint64_t len);
pvm_status pvm_write(pvm_t *vm, uint64_t addr, const uint8_t *buf, uint64_t len);
/* PVM_OK if every byte is readable (PVM_ACCESS_READ) or writable (PVM_ACCESS_READ_WRITE), else
   PVM_INACCESSIBLE; copies nothing. len 0 is PVM_OK; PVM_ACCESS_NONE is PVM_ERR_BAD_ARG. */
pvm_status pvm_check_access(const pvm_t *vm, uint64_t addr, uint64_t len, uint32_t mode);

/* Pages page..page+count, page + count <= 2^32 / 4096. Neither looks at current access.
   Addresses below 2^16 are never accessible, whatever was set. */
pvm_status pvm_set_access(pvm_t *vm, uint64_t page, uint64_t count, uint32_t mode); /* keeps contents */
pvm_status pvm_zero(pvm_t *vm, uint64_t page, uint64_t count);                      /* keeps access */

#ifdef __cplusplus
}
#endif
#endif
