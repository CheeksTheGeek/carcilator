// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vtim__pch.h"

//============================================================
// Constructors

Vtim::Vtim(VerilatedContext* _vcontextp__, const char* _vcname__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vtim__Syms(contextp(), _vcname__, this)}
    , cnt{vlSymsp->TOP.cnt}
    , rootp{&(vlSymsp->TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vtim::Vtim(const char* _vcname__)
    : Vtim(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vtim::~Vtim() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vtim___024root___eval_debug_assertions(Vtim___024root* vlSelf);
#endif  // VL_DEBUG
void Vtim___024root___eval_static(Vtim___024root* vlSelf);
void Vtim___024root___eval_initial(Vtim___024root* vlSelf);
void Vtim___024root___eval_settle(Vtim___024root* vlSelf);
void Vtim___024root___eval(Vtim___024root* vlSelf);

void Vtim::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vtim::eval_step\n"); );
#ifdef VL_DEBUG
    // Debug assertions
    Vtim___024root___eval_debug_assertions(&(vlSymsp->TOP));
#endif  // VL_DEBUG
    vlSymsp->clearTriggeredEvents();
    vlSymsp->__Vm_deleter.deleteAll();
    if (VL_UNLIKELY(!vlSymsp->__Vm_didInit)) {
        vlSymsp->__Vm_didInit = true;
        VL_DEBUG_IF(VL_DBG_MSGF("+ Initial\n"););
        Vtim___024root___eval_static(&(vlSymsp->TOP));
        Vtim___024root___eval_initial(&(vlSymsp->TOP));
        Vtim___024root___eval_settle(&(vlSymsp->TOP));
    }
    VL_DEBUG_IF(VL_DBG_MSGF("+ Eval\n"););
    Vtim___024root___eval(&(vlSymsp->TOP));
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

//============================================================
// Events and timing
bool Vtim::eventsPending() { return !vlSymsp->TOP.__VdlySched.empty(); }

uint64_t Vtim::nextTimeSlot() { return vlSymsp->TOP.__VdlySched.nextTimeSlot(); }

//============================================================
// Utilities

const char* Vtim::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

void Vtim___024root___eval_final(Vtim___024root* vlSelf);

VL_ATTR_COLD void Vtim::final() {
    Vtim___024root___eval_final(&(vlSymsp->TOP));
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vtim::hierName() const { return vlSymsp->name(); }
const char* Vtim::modelName() const { return "Vtim"; }
unsigned Vtim::threads() const { return 1; }
void Vtim::prepareClone() const { contextp()->prepareClone(); }
void Vtim::atClone() const {
    contextp()->threadPoolpOnClone();
}
