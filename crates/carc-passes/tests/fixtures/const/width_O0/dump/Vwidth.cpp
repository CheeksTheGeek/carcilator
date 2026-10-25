// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vwidth__pch.h"

//============================================================
// Constructors

Vwidth::Vwidth(VerilatedContext* _vcontextp__, const char* _vcname__)
    : Vwidth{_vcontextp__, _vcname__, true} {}

Vwidth::Vwidth(VerilatedContext* _vcontextp__, const char* _vcname__, bool _vcisRoot__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vwidth__Syms(contextp(), this, _vcname__, _vcisRoot__)}
    , m_evalLoop{*this, /*convergeLimit:*/ 10000}
    , a1{vlSymsp->vlInst.TOP.__VprimaryPorts.a1}
    , b1{vlSymsp->vlInst.TOP.__VprimaryPorts.b1}
    , a32{vlSymsp->vlInst.TOP.__VprimaryPorts.a32}
    , b32{vlSymsp->vlInst.TOP.__VprimaryPorts.b32}
    , a33{vlSymsp->vlInst.TOP.__VprimaryPorts.a33}
    , a64{vlSymsp->vlInst.TOP.__VprimaryPorts.a64}
    , b64{vlSymsp->vlInst.TOP.__VprimaryPorts.b64}
    , a65{vlSymsp->vlInst.TOP.__VprimaryPorts.a65}
    , a128{vlSymsp->vlInst.TOP.__VprimaryPorts.a128}
    , b128{vlSymsp->vlInst.TOP.__VprimaryPorts.b128}
    , s32{vlSymsp->vlInst.TOP.__VprimaryPorts.s32}
    , s64{vlSymsp->vlInst.TOP.__VprimaryPorts.s64}
    , y1{vlSymsp->vlInst.TOP.__VprimaryPorts.y1}
    , y32{vlSymsp->vlInst.TOP.__VprimaryPorts.y32}
    , y33{vlSymsp->vlInst.TOP.__VprimaryPorts.y33}
    , y64{vlSymsp->vlInst.TOP.__VprimaryPorts.y64}
    , y65{vlSymsp->vlInst.TOP.__VprimaryPorts.y65}
    , y128{vlSymsp->vlInst.TOP.__VprimaryPorts.y128}
    , ys32{vlSymsp->vlInst.TOP.__VprimaryPorts.ys32}
    , ys64{vlSymsp->vlInst.TOP.__VprimaryPorts.ys64}
    , __PVT__t{vlSymsp->vlInst.TOP.__PVT__t}
    , __PVT____024unit{vlSymsp->vlInst.TOP.__PVT____024unit}
    , rootp{&(vlSymsp->vlInst.TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vwidth::Vwidth(const char* _vcname__)
    : Vwidth(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vwidth::~Vwidth() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vwidth___024root___eval_debug_assertions(Vwidth___024root* vlSelf);
#endif  // VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___eval_static(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_initial(Vwidth___024root* vlSelf);
VL_ATTR_COLD bool Vwidth___024root___eval_stl(Vwidth___024root* vlSelf, ::CData/*0:0*/ firstIteration);
void Vwidth___024root___eval_sample(Vwidth___024root* vlSelf);
bool Vwidth___024root___eval_ico(Vwidth___024root* vlSelf, ::CData/*0:0*/ firstIteration);
bool Vwidth___024root___eval_act(Vwidth___024root* vlSelf);
bool Vwidth___024root___eval_inact(Vwidth___024root* vlSelf);
bool Vwidth___024root___eval_nba(Vwidth___024root* vlSelf);
bool Vwidth___024root___eval_obs(Vwidth___024root* vlSelf);
bool Vwidth___024root___eval_react(Vwidth___024root* vlSelf);
void Vwidth___024root___eval_postponed(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_final(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__stl(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__ico(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__act(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__nba(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__obs(Vwidth___024root* vlSelf);
VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__react(Vwidth___024root* vlSelf);

void Vwidth::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vwidth::eval_step\n"); );
    m_evalLoop.eval();
}

void Vwidth::evalBegin() {
#ifdef VL_DEBUG
    // Debug assertions
    Vwidth___024root___eval_debug_assertions(&(vlSymsp->vlInst.TOP));
#endif  // VL_DEBUG
    vlSymsp->__Vm_deleter.deleteAll();
}

void Vwidth::evalEnd() {
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

void Vwidth::evalStatic() {
    Vwidth___024root___eval_static(&(vlSymsp->vlInst.TOP));
}

void Vwidth::evalInitial() {
    Vwidth___024root___eval_initial(&(vlSymsp->vlInst.TOP));
}

bool Vwidth::evalStl(bool firstIteration) {
    return Vwidth___024root___eval_stl(&(vlSymsp->vlInst.TOP), firstIteration);
}

void Vwidth::evalSample() {
    Vwidth___024root___eval_sample(&(vlSymsp->vlInst.TOP));
}

bool Vwidth::evalIco(bool firstIteration) {
    return Vwidth___024root___eval_ico(&(vlSymsp->vlInst.TOP), firstIteration);
}

bool Vwidth::evalAct() {
    return Vwidth___024root___eval_act(&(vlSymsp->vlInst.TOP));
}

bool Vwidth::evalInact() {
    return Vwidth___024root___eval_inact(&(vlSymsp->vlInst.TOP));
}

bool Vwidth::evalNba() {
    return Vwidth___024root___eval_nba(&(vlSymsp->vlInst.TOP));
}

bool Vwidth::evalObs() {
    return Vwidth___024root___eval_obs(&(vlSymsp->vlInst.TOP));
}

bool Vwidth::evalReact() {
    return Vwidth___024root___eval_react(&(vlSymsp->vlInst.TOP));
}

void Vwidth::evalPostponed() {
    Vwidth___024root___eval_postponed(&(vlSymsp->vlInst.TOP));
}

void Vwidth::evalFinal() {
    Vwidth___024root___eval_final(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vwidth::dumpTriggersStl() {
    Vwidth___024root___eval_dump_triggers__stl(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vwidth::dumpTriggersIco() {
    Vwidth___024root___eval_dump_triggers__ico(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vwidth::dumpTriggersAct() {
    Vwidth___024root___eval_dump_triggers__act(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vwidth::dumpTriggersNba() {
    Vwidth___024root___eval_dump_triggers__nba(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vwidth::dumpTriggersObs() {
    Vwidth___024root___eval_dump_triggers__obs(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vwidth::dumpTriggersReact() {
    Vwidth___024root___eval_dump_triggers__react(&(vlSymsp->vlInst.TOP));
}

//============================================================
// Events and timing
bool Vwidth::eventsPending() { return false; }

uint64_t Vwidth::nextTimeSlot() {
    VL_FATAL_MT(__FILE__, __LINE__, "", "No delays in the design");
    return 0;
}

//============================================================
// Utilities

const char* Vwidth::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

VL_ATTR_COLD void Vwidth::final() {
    contextp()->executingFinal(true);
    evalFinal();
    contextp()->executingFinal(false);
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vwidth::hierName() const { return vlSymsp->name(); }
const char* Vwidth::modelName() const { return "Vwidth"; }
unsigned Vwidth::threads() const { return 1; }
void Vwidth::prepareClone() const { contextp()->prepareClone(); }
void Vwidth::atClone() const {
    contextp()->threadPoolpOnClone();
}
