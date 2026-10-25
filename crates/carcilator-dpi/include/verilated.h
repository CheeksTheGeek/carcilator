// A stand-in for Verilator's verilated.h, which Carcilator never compiles. It declares only the
// static debug entry points that user DPI code calls; they are defined by the carcilator binary.
#ifndef CARCILATOR_VERILATED_H
#define CARCILATOR_VERILATED_H
#include "svdpi.h"
#ifdef __cplusplus
struct Verilated {
    static void scopesDump();
    static void internalsDump();
};
#endif
#endif
