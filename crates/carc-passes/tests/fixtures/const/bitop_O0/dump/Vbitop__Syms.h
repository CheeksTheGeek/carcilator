// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Symbol table internal header
//
// Internal details; most calling programs do not need this header,
// unless using verilator public meta comments.

#ifndef VERILATED_VBITOP__SYMS_H_
#define VERILATED_VBITOP__SYMS_H_  // guard

#include "verilated.h"

// INCLUDE MODEL CLASS

#include "Vbitop.h"

// INCLUDE MODULE CLASSES
#include "Vbitop___024root.h"
#include "Vbitop_t.h"
#include "Vbitop___024unit.h"

// SYMS CLASS (contains all model state)
class alignas(VL_CACHE_LINE_BYTES) Vbitop__Syms final : public VerilatedSyms {
  public:
    // INTERNAL STATE
    Vbitop* const __Vm_modelp;
    const bool __Vm_isRoot;
    std::string __Vm_topNames[2];
    VlDeleter __Vm_deleter;
    bool& __Vm_didInit;

    // MODULE INSTANCE STATE
    union {
        struct {
            Vbitop___024root               TOP;
            Vbitop_t                       TOP__t;
        } vlInst;
    };

    // CONSTRUCTORS
    Vbitop__Syms(VerilatedContext* contextp, Vbitop* modelp, const char* namep, bool isRoot);
    ~Vbitop__Syms();

    // METHODS
    const char* name() const { return vlInst.TOP.vlNamep; }
};

#endif  // guard
