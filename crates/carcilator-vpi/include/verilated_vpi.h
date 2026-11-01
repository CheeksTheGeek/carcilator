// Stand-in for Verilator's verilated_vpi.h (see verilated.h).
#ifndef CARCILATOR_VERILATED_VPI_H
#define CARCILATOR_VERILATED_VPI_H
#include "verilated.h"
#include "sv_vpi_user.h"
#include "vpi_user.h"

extern "C" {
int carc_shim_vpi_call_cbs(uint32_t reason);
int carc_shim_vpi_call_value_cbs(void);
uint64_t carc_shim_vpi_cb_next_deadline(void);
void carc_shim_vpi_call_timed_cbs(void);
int carc_shim_vpi_has_cbs(uint32_t reason);
int carc_shim_vpi_eval_needed(void);
void carc_shim_vpi_clear_eval_needed(void);
void carc_shim_vpi_do_inertial_puts(void);
}

class VerilatedVpi {
public:
    static bool callCbs(uint32_t reason) { return carc_shim_vpi_call_cbs(reason) != 0; }
    static bool callValueCbs() { return carc_shim_vpi_call_value_cbs() != 0; }
    static uint64_t cbNextDeadline() { return carc_shim_vpi_cb_next_deadline(); }
    static void callTimedCbs() { carc_shim_vpi_call_timed_cbs(); }
    static bool hasCbs(uint32_t reason) { return carc_shim_vpi_has_cbs(reason) != 0; }
    static bool evalNeeded() { return carc_shim_vpi_eval_needed() != 0; }
    static void clearEvalNeeded() { carc_shim_vpi_clear_eval_needed(); }
    static void doInertialPuts() { carc_shim_vpi_do_inertial_puts(); }
    static void selfTest() {}
    static void dumpCbs() {}
};

#endif
