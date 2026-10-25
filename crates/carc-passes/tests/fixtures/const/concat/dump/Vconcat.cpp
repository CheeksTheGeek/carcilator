// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vconcat__pch.h"

//============================================================
// Constructors

Vconcat::Vconcat(VerilatedContext* _vcontextp__, const char* _vcname__)
    : Vconcat{_vcontextp__, _vcname__, true} {}

Vconcat::Vconcat(VerilatedContext* _vcontextp__, const char* _vcname__, bool _vcisRoot__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vconcat__Syms(contextp(), this, _vcname__, _vcisRoot__)}
    , m_evalLoop{*this, /*convergeLimit:*/ 10000}
    , a{vlSymsp->vlInst.TOP.__VprimaryPorts.a}
    , b{vlSymsp->vlInst.TOP.__VprimaryPorts.b}
    , w{vlSymsp->vlInst.TOP.__VprimaryPorts.w}
    , q{vlSymsp->vlInst.TOP.__VprimaryPorts.q}
    , y1{vlSymsp->vlInst.TOP.__VprimaryPorts.y1}
    , y2{vlSymsp->vlInst.TOP.__VprimaryPorts.y2}
    , y3{vlSymsp->vlInst.TOP.__VprimaryPorts.y3}
    , y4{vlSymsp->vlInst.TOP.__VprimaryPorts.y4}
    , y5{vlSymsp->vlInst.TOP.__VprimaryPorts.y5}
    , y6{vlSymsp->vlInst.TOP.__VprimaryPorts.y6}
    , y7{vlSymsp->vlInst.TOP.__VprimaryPorts.y7}
    , rootp{&(vlSymsp->vlInst.TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vconcat::Vconcat(const char* _vcname__)
    : Vconcat(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vconcat::~Vconcat() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vconcat___024root___eval_debug_assertions(Vconcat___024root* vlSelf);
#endif  // VL_DEBUG
VL_ATTR_COLD void Vconcat___024root___eval_static(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_initial(Vconcat___024root* vlSelf);
VL_ATTR_COLD bool Vconcat___024root___eval_stl(Vconcat___024root* vlSelf, ::CData/*0:0*/ firstIteration);
void Vconcat___024root___eval_sample(Vconcat___024root* vlSelf);
bool Vconcat___024root___eval_ico(Vconcat___024root* vlSelf, ::CData/*0:0*/ firstIteration);
bool Vconcat___024root___eval_act(Vconcat___024root* vlSelf);
bool Vconcat___024root___eval_inact(Vconcat___024root* vlSelf);
bool Vconcat___024root___eval_nba(Vconcat___024root* vlSelf);
bool Vconcat___024root___eval_obs(Vconcat___024root* vlSelf);
bool Vconcat___024root___eval_react(Vconcat___024root* vlSelf);
void Vconcat___024root___eval_postponed(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_final(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__stl(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__ico(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__act(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__nba(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__obs(Vconcat___024root* vlSelf);
VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__react(Vconcat___024root* vlSelf);

void Vconcat::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vconcat::eval_step\n"); );
    m_evalLoop.eval();
}

void Vconcat::evalBegin() {
#ifdef VL_DEBUG
    // Debug assertions
    Vconcat___024root___eval_debug_assertions(&(vlSymsp->vlInst.TOP));
#endif  // VL_DEBUG
    vlSymsp->__Vm_deleter.deleteAll();
}

void Vconcat::evalEnd() {
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

void Vconcat::evalStatic() {
    Vconcat___024root___eval_static(&(vlSymsp->vlInst.TOP));
}

void Vconcat::evalInitial() {
    Vconcat___024root___eval_initial(&(vlSymsp->vlInst.TOP));
}

bool Vconcat::evalStl(bool firstIteration) {
    return Vconcat___024root___eval_stl(&(vlSymsp->vlInst.TOP), firstIteration);
}

void Vconcat::evalSample() {
    Vconcat___024root___eval_sample(&(vlSymsp->vlInst.TOP));
}

bool Vconcat::evalIco(bool firstIteration) {
    return Vconcat___024root___eval_ico(&(vlSymsp->vlInst.TOP), firstIteration);
}

bool Vconcat::evalAct() {
    return Vconcat___024root___eval_act(&(vlSymsp->vlInst.TOP));
}

bool Vconcat::evalInact() {
    return Vconcat___024root___eval_inact(&(vlSymsp->vlInst.TOP));
}

bool Vconcat::evalNba() {
    return Vconcat___024root___eval_nba(&(vlSymsp->vlInst.TOP));
}

bool Vconcat::evalObs() {
    return Vconcat___024root___eval_obs(&(vlSymsp->vlInst.TOP));
}

bool Vconcat::evalReact() {
    return Vconcat___024root___eval_react(&(vlSymsp->vlInst.TOP));
}

void Vconcat::evalPostponed() {
    Vconcat___024root___eval_postponed(&(vlSymsp->vlInst.TOP));
}

void Vconcat::evalFinal() {
    Vconcat___024root___eval_final(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vconcat::dumpTriggersStl() {
    Vconcat___024root___eval_dump_triggers__stl(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vconcat::dumpTriggersIco() {
    Vconcat___024root___eval_dump_triggers__ico(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vconcat::dumpTriggersAct() {
    Vconcat___024root___eval_dump_triggers__act(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vconcat::dumpTriggersNba() {
    Vconcat___024root___eval_dump_triggers__nba(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vconcat::dumpTriggersObs() {
    Vconcat___024root___eval_dump_triggers__obs(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vconcat::dumpTriggersReact() {
    Vconcat___024root___eval_dump_triggers__react(&(vlSymsp->vlInst.TOP));
}

//============================================================
// Events and timing
bool Vconcat::eventsPending() { return false; }

uint64_t Vconcat::nextTimeSlot() {
    VL_FATAL_MT(__FILE__, __LINE__, "", "No delays in the design");
    return 0;
}

//============================================================
// Utilities

const char* Vconcat::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

VL_ATTR_COLD void Vconcat::final() {
    contextp()->executingFinal(true);
    evalFinal();
    contextp()->executingFinal(false);
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vconcat::hierName() const { return vlSymsp->name(); }
const char* Vconcat::modelName() const { return "Vconcat"; }
unsigned Vconcat::threads() const { return 1; }
void Vconcat::prepareClone() const { contextp()->prepareClone(); }
void Vconcat::atClone() const {
    contextp()->threadPoolpOnClone();
}
