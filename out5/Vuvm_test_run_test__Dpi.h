// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Prototypes for DPI import and export functions.
//
// Verilator includes this file in all generated .cpp files that use DPI functions.
// Manually include this file where DPI .c import functions are declared to ensure
// the C functions match the expectations of the DPI imports.

#ifndef VERILATED_VUVM_TEST_RUN_TEST__DPI_H_
#define VERILATED_VUVM_TEST_RUN_TEST__DPI_H_  // guard

#include "svdpi.h"

#ifdef __cplusplus
extern "C" {
#endif


// DPI EXPORTS
extern void m__uvm_report_dpi(int severity, const char* id, const char* message, int verbosity, const char* filename, int line);
extern void uvm_polling_value_change_notify(int sv_key);

#ifdef __cplusplus
}
#endif

#endif  // guard
