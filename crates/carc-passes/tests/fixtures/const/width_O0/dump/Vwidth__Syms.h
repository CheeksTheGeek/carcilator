// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Symbol table internal header
//
// Internal details; most calling programs do not need this header,
// unless using verilator public meta comments.

#ifndef VERILATED_VWIDTH__SYMS_H_
#define VERILATED_VWIDTH__SYMS_H_  // guard

#include "verilated.h"

// INCLUDE MODEL CLASS

#include "Vwidth.h"

// INCLUDE MODULE CLASSES
#include "Vwidth___024root.h"
#include "Vwidth_t.h"
#include "Vwidth___024unit.h"

// SYMS CLASS (contains all model state)
class alignas(VL_CACHE_LINE_BYTES) Vwidth__Syms final : public VerilatedSyms {
  public:
    // INTERNAL STATE
    Vwidth* const __Vm_modelp;
    const bool __Vm_isRoot;
    std::string __Vm_topNames[2];
    VlDeleter __Vm_deleter;
    bool& __Vm_didInit;

    // MODULE INSTANCE STATE
    union {
        struct {
            Vwidth___024root               TOP;
            Vwidth_t                       TOP__t;
        } vlInst;
    };

    // CONSTRUCTORS
    Vwidth__Syms(VerilatedContext* contextp, Vwidth* modelp, const char* namep, bool isRoot);
    ~Vwidth__Syms();

    // METHODS
    const char* name() const { return vlInst.TOP.vlNamep; }
};

#endif  // guard
