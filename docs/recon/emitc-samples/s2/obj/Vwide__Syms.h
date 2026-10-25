// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Symbol table internal header
//
// Internal details; most calling programs do not need this header,
// unless using verilator public meta comments.

#ifndef VERILATED_VWIDE__SYMS_H_
#define VERILATED_VWIDE__SYMS_H_  // guard

#include "verilated.h"

// INCLUDE MODEL CLASS

#include "Vwide.h"

// INCLUDE MODULE CLASSES
#include "Vwide___024root.h"

// SYMS CLASS (contains all model state)
class alignas(VL_CACHE_LINE_BYTES)Vwide__Syms final : public VerilatedSyms {
  public:
    // INTERNAL STATE
    Vwide* const __Vm_modelp;
    VlDeleter __Vm_deleter;
    bool __Vm_didInit = false;

    // MODULE INSTANCE STATE
    Vwide___024root                TOP;

    // CONSTRUCTORS
    Vwide__Syms(VerilatedContext* contextp, const char* namep, Vwide* modelp);
    ~Vwide__Syms();

    // METHODS
    const char* name() { return TOP.name(); }
};

#endif  // guard
