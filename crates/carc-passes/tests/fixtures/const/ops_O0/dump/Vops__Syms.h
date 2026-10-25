// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Symbol table internal header
//
// Internal details; most calling programs do not need this header,
// unless using verilator public meta comments.

#ifndef VERILATED_VOPS__SYMS_H_
#define VERILATED_VOPS__SYMS_H_  // guard

#include "verilated.h"

// INCLUDE MODEL CLASS

#include "Vops.h"

// INCLUDE MODULE CLASSES
#include "Vops___024root.h"
#include "Vops_t.h"
#include "Vops___024unit.h"

// SYMS CLASS (contains all model state)
class alignas(VL_CACHE_LINE_BYTES) Vops__Syms final : public VerilatedSyms {
  public:
    // INTERNAL STATE
    Vops* const __Vm_modelp;
    const bool __Vm_isRoot;
    std::string __Vm_topNames[2];
    VlDeleter __Vm_deleter;
    bool& __Vm_didInit;

    // MODULE INSTANCE STATE
    union {
        struct {
            Vops___024root                 TOP;
            Vops_t                         TOP__t;
        } vlInst;
    };

    // CONSTRUCTORS
    Vops__Syms(VerilatedContext* contextp, Vops* modelp, const char* namep, bool isRoot);
    ~Vops__Syms();

    // METHODS
    const char* name() const { return vlInst.TOP.vlNamep; }
};

#endif  // guard
