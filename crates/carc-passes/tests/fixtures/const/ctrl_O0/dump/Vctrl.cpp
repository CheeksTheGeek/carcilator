// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vctrl__pch.h"

//============================================================
// Constructors

Vctrl::Vctrl(VerilatedContext* _vcontextp__, const char* _vcname__)
    : Vctrl{_vcontextp__, _vcname__, true} {}

Vctrl::Vctrl(VerilatedContext* _vcontextp__, const char* _vcname__, bool _vcisRoot__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vctrl__Syms(contextp(), this, _vcname__, _vcisRoot__)}
    , m_evalLoop{*this, /*convergeLimit:*/ 10000}
    , clk{vlSymsp->vlInst.TOP.__VprimaryPorts.clk}
    , sel{vlSymsp->vlInst.TOP.__VprimaryPorts.sel}
    , a{vlSymsp->vlInst.TOP.__VprimaryPorts.a}
    , b{vlSymsp->vlInst.TOP.__VprimaryPorts.b}
    , y{vlSymsp->vlInst.TOP.__VprimaryPorts.y}
    , z{vlSymsp->vlInst.TOP.__VprimaryPorts.z}
    , w{vlSymsp->vlInst.TOP.__VprimaryPorts.w}
    , __PVT__t{vlSymsp->vlInst.TOP.__PVT__t}
    , __PVT____024unit{vlSymsp->vlInst.TOP.__PVT____024unit}
    , rootp{&(vlSymsp->vlInst.TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vctrl::Vctrl(const char* _vcname__)
    : Vctrl(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vctrl::~Vctrl() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vctrl___024root___eval_debug_assertions(Vctrl___024root* vlSelf);
#endif  // VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___eval_static(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_initial(Vctrl___024root* vlSelf);
VL_ATTR_COLD bool Vctrl___024root___eval_stl(Vctrl___024root* vlSelf, ::CData/*0:0*/ firstIteration);
void Vctrl___024root___eval_sample(Vctrl___024root* vlSelf);
bool Vctrl___024root___eval_ico(Vctrl___024root* vlSelf, ::CData/*0:0*/ firstIteration);
bool Vctrl___024root___eval_act(Vctrl___024root* vlSelf);
bool Vctrl___024root___eval_inact(Vctrl___024root* vlSelf);
bool Vctrl___024root___eval_nba(Vctrl___024root* vlSelf);
bool Vctrl___024root___eval_obs(Vctrl___024root* vlSelf);
bool Vctrl___024root___eval_react(Vctrl___024root* vlSelf);
void Vctrl___024root___eval_postponed(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_final(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__stl(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__ico(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__act(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__nba(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__obs(Vctrl___024root* vlSelf);
VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__react(Vctrl___024root* vlSelf);

void Vctrl::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vctrl::eval_step\n"); );
    m_evalLoop.eval();
}

void Vctrl::evalBegin() {
#ifdef VL_DEBUG
    // Debug assertions
    Vctrl___024root___eval_debug_assertions(&(vlSymsp->vlInst.TOP));
#endif  // VL_DEBUG
    vlSymsp->__Vm_deleter.deleteAll();
}

void Vctrl::evalEnd() {
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

void Vctrl::evalStatic() {
    Vctrl___024root___eval_static(&(vlSymsp->vlInst.TOP));
}

void Vctrl::evalInitial() {
    Vctrl___024root___eval_initial(&(vlSymsp->vlInst.TOP));
}

bool Vctrl::evalStl(bool firstIteration) {
    return Vctrl___024root___eval_stl(&(vlSymsp->vlInst.TOP), firstIteration);
}

void Vctrl::evalSample() {
    Vctrl___024root___eval_sample(&(vlSymsp->vlInst.TOP));
}

bool Vctrl::evalIco(bool firstIteration) {
    return Vctrl___024root___eval_ico(&(vlSymsp->vlInst.TOP), firstIteration);
}

bool Vctrl::evalAct() {
    return Vctrl___024root___eval_act(&(vlSymsp->vlInst.TOP));
}

bool Vctrl::evalInact() {
    return Vctrl___024root___eval_inact(&(vlSymsp->vlInst.TOP));
}

bool Vctrl::evalNba() {
    return Vctrl___024root___eval_nba(&(vlSymsp->vlInst.TOP));
}

bool Vctrl::evalObs() {
    return Vctrl___024root___eval_obs(&(vlSymsp->vlInst.TOP));
}

bool Vctrl::evalReact() {
    return Vctrl___024root___eval_react(&(vlSymsp->vlInst.TOP));
}

void Vctrl::evalPostponed() {
    Vctrl___024root___eval_postponed(&(vlSymsp->vlInst.TOP));
}

void Vctrl::evalFinal() {
    Vctrl___024root___eval_final(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vctrl::dumpTriggersStl() {
    Vctrl___024root___eval_dump_triggers__stl(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vctrl::dumpTriggersIco() {
    Vctrl___024root___eval_dump_triggers__ico(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vctrl::dumpTriggersAct() {
    Vctrl___024root___eval_dump_triggers__act(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vctrl::dumpTriggersNba() {
    Vctrl___024root___eval_dump_triggers__nba(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vctrl::dumpTriggersObs() {
    Vctrl___024root___eval_dump_triggers__obs(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vctrl::dumpTriggersReact() {
    Vctrl___024root___eval_dump_triggers__react(&(vlSymsp->vlInst.TOP));
}

//============================================================
// Events and timing
bool Vctrl::eventsPending() { return false; }

uint64_t Vctrl::nextTimeSlot() {
    VL_FATAL_MT(__FILE__, __LINE__, "", "No delays in the design");
    return 0;
}

//============================================================
// Utilities

const char* Vctrl::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

VL_ATTR_COLD void Vctrl::final() {
    contextp()->executingFinal(true);
    evalFinal();
    contextp()->executingFinal(false);
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vctrl::hierName() const { return vlSymsp->name(); }
const char* Vctrl::modelName() const { return "Vctrl"; }
unsigned Vctrl::threads() const { return 1; }
void Vctrl::prepareClone() const { contextp()->prepareClone(); }
void Vctrl::atClone() const {
    contextp()->threadPoolpOnClone();
}
