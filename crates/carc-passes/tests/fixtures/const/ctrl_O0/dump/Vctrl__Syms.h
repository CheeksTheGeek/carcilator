// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Symbol table internal header
//
// Internal details; most calling programs do not need this header,
// unless using verilator public meta comments.

#ifndef VERILATED_VCTRL__SYMS_H_
#define VERILATED_VCTRL__SYMS_H_  // guard

#include "verilated.h"

// INCLUDE MODEL CLASS

#include "Vctrl.h"

// INCLUDE MODULE CLASSES
#include "Vctrl___024root.h"
#include "Vctrl_t.h"
#include "Vctrl___024unit.h"

// SYMS CLASS (contains all model state)
class alignas(VL_CACHE_LINE_BYTES) Vctrl__Syms final : public VerilatedSyms {
  public:
    // INTERNAL STATE
    Vctrl* const __Vm_modelp;
    const bool __Vm_isRoot;
    std::string __Vm_topNames[2];
    VlDeleter __Vm_deleter;
    bool& __Vm_didInit;

    // MODULE INSTANCE STATE
    union {
        struct {
            Vctrl___024root                TOP;
            Vctrl_t                        TOP__t;
        } vlInst;
    };

    // CONSTRUCTORS
    Vctrl__Syms(VerilatedContext* contextp, Vctrl* modelp, const char* namep, bool isRoot);
    ~Vctrl__Syms();

    // METHODS
    const char* name() const { return vlInst.TOP.vlNamep; }
};

#endif  // guard
