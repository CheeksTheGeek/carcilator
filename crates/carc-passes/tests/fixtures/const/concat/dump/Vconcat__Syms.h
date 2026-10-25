// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Symbol table internal header
//
// Internal details; most calling programs do not need this header,
// unless using verilator public meta comments.

#ifndef VERILATED_VCONCAT__SYMS_H_
#define VERILATED_VCONCAT__SYMS_H_  // guard

#include "verilated.h"

// INCLUDE MODEL CLASS

#include "Vconcat.h"

// INCLUDE MODULE CLASSES
#include "Vconcat___024root.h"

// SYMS CLASS (contains all model state)
class alignas(VL_CACHE_LINE_BYTES) Vconcat__Syms final : public VerilatedSyms {
  public:
    // INTERNAL STATE
    Vconcat* const __Vm_modelp;
    const bool __Vm_isRoot;
    std::string __Vm_topNames[2];
    VlDeleter __Vm_deleter;
    bool& __Vm_didInit;

    // MODULE INSTANCE STATE
    union {
        struct {
            Vconcat___024root              TOP;
        } vlInst;
    };

    // CONSTRUCTORS
    Vconcat__Syms(VerilatedContext* contextp, Vconcat* modelp, const char* namep, bool isRoot);
    ~Vconcat__Syms();

    // METHODS
    const char* name() const { return vlInst.TOP.vlNamep; }
};

#endif  // guard
