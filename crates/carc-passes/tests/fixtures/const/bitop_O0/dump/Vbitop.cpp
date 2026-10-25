// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vbitop__pch.h"

//============================================================
// Constructors

Vbitop::Vbitop(VerilatedContext* _vcontextp__, const char* _vcname__)
    : Vbitop{_vcontextp__, _vcname__, true} {}

Vbitop::Vbitop(VerilatedContext* _vcontextp__, const char* _vcname__, bool _vcisRoot__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vbitop__Syms(contextp(), this, _vcname__, _vcisRoot__)}
    , m_evalLoop{*this, /*convergeLimit:*/ 10000}
    , a{vlSymsp->vlInst.TOP.__VprimaryPorts.a}
    , b{vlSymsp->vlInst.TOP.__VprimaryPorts.b}
    , c{vlSymsp->vlInst.TOP.__VprimaryPorts.c}
    , w{vlSymsp->vlInst.TOP.__VprimaryPorts.w}
    , p{vlSymsp->vlInst.TOP.__VprimaryPorts.p}
    , q{vlSymsp->vlInst.TOP.__VprimaryPorts.q}
    , r{vlSymsp->vlInst.TOP.__VprimaryPorts.r}
    , o1{vlSymsp->vlInst.TOP.__VprimaryPorts.o1}
    , o2{vlSymsp->vlInst.TOP.__VprimaryPorts.o2}
    , o3{vlSymsp->vlInst.TOP.__VprimaryPorts.o3}
    , o4{vlSymsp->vlInst.TOP.__VprimaryPorts.o4}
    , o5{vlSymsp->vlInst.TOP.__VprimaryPorts.o5}
    , o6{vlSymsp->vlInst.TOP.__VprimaryPorts.o6}
    , o7{vlSymsp->vlInst.TOP.__VprimaryPorts.o7}
    , __PVT__t{vlSymsp->vlInst.TOP.__PVT__t}
    , __PVT____024unit{vlSymsp->vlInst.TOP.__PVT____024unit}
    , rootp{&(vlSymsp->vlInst.TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vbitop::Vbitop(const char* _vcname__)
    : Vbitop(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vbitop::~Vbitop() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vbitop___024root___eval_debug_assertions(Vbitop___024root* vlSelf);
#endif  // VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___eval_static(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_initial(Vbitop___024root* vlSelf);
VL_ATTR_COLD bool Vbitop___024root___eval_stl(Vbitop___024root* vlSelf, ::CData/*0:0*/ firstIteration);
void Vbitop___024root___eval_sample(Vbitop___024root* vlSelf);
bool Vbitop___024root___eval_ico(Vbitop___024root* vlSelf, ::CData/*0:0*/ firstIteration);
bool Vbitop___024root___eval_act(Vbitop___024root* vlSelf);
bool Vbitop___024root___eval_inact(Vbitop___024root* vlSelf);
bool Vbitop___024root___eval_nba(Vbitop___024root* vlSelf);
bool Vbitop___024root___eval_obs(Vbitop___024root* vlSelf);
bool Vbitop___024root___eval_react(Vbitop___024root* vlSelf);
void Vbitop___024root___eval_postponed(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_final(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__stl(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__ico(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__act(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__nba(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__obs(Vbitop___024root* vlSelf);
VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__react(Vbitop___024root* vlSelf);

void Vbitop::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vbitop::eval_step\n"); );
    m_evalLoop.eval();
}

void Vbitop::evalBegin() {
#ifdef VL_DEBUG
    // Debug assertions
    Vbitop___024root___eval_debug_assertions(&(vlSymsp->vlInst.TOP));
#endif  // VL_DEBUG
    vlSymsp->__Vm_deleter.deleteAll();
}

void Vbitop::evalEnd() {
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

void Vbitop::evalStatic() {
    Vbitop___024root___eval_static(&(vlSymsp->vlInst.TOP));
}

void Vbitop::evalInitial() {
    Vbitop___024root___eval_initial(&(vlSymsp->vlInst.TOP));
}

bool Vbitop::evalStl(bool firstIteration) {
    return Vbitop___024root___eval_stl(&(vlSymsp->vlInst.TOP), firstIteration);
}

void Vbitop::evalSample() {
    Vbitop___024root___eval_sample(&(vlSymsp->vlInst.TOP));
}

bool Vbitop::evalIco(bool firstIteration) {
    return Vbitop___024root___eval_ico(&(vlSymsp->vlInst.TOP), firstIteration);
}

bool Vbitop::evalAct() {
    return Vbitop___024root___eval_act(&(vlSymsp->vlInst.TOP));
}

bool Vbitop::evalInact() {
    return Vbitop___024root___eval_inact(&(vlSymsp->vlInst.TOP));
}

bool Vbitop::evalNba() {
    return Vbitop___024root___eval_nba(&(vlSymsp->vlInst.TOP));
}

bool Vbitop::evalObs() {
    return Vbitop___024root___eval_obs(&(vlSymsp->vlInst.TOP));
}

bool Vbitop::evalReact() {
    return Vbitop___024root___eval_react(&(vlSymsp->vlInst.TOP));
}

void Vbitop::evalPostponed() {
    Vbitop___024root___eval_postponed(&(vlSymsp->vlInst.TOP));
}

void Vbitop::evalFinal() {
    Vbitop___024root___eval_final(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vbitop::dumpTriggersStl() {
    Vbitop___024root___eval_dump_triggers__stl(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vbitop::dumpTriggersIco() {
    Vbitop___024root___eval_dump_triggers__ico(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vbitop::dumpTriggersAct() {
    Vbitop___024root___eval_dump_triggers__act(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vbitop::dumpTriggersNba() {
    Vbitop___024root___eval_dump_triggers__nba(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vbitop::dumpTriggersObs() {
    Vbitop___024root___eval_dump_triggers__obs(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vbitop::dumpTriggersReact() {
    Vbitop___024root___eval_dump_triggers__react(&(vlSymsp->vlInst.TOP));
}

//============================================================
// Events and timing
bool Vbitop::eventsPending() { return false; }

uint64_t Vbitop::nextTimeSlot() {
    VL_FATAL_MT(__FILE__, __LINE__, "", "No delays in the design");
    return 0;
}

//============================================================
// Utilities

const char* Vbitop::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

VL_ATTR_COLD void Vbitop::final() {
    contextp()->executingFinal(true);
    evalFinal();
    contextp()->executingFinal(false);
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vbitop::hierName() const { return vlSymsp->name(); }
const char* Vbitop::modelName() const { return "Vbitop"; }
unsigned Vbitop::threads() const { return 1; }
void Vbitop::prepareClone() const { contextp()->prepareClone(); }
void Vbitop::atClone() const {
    contextp()->threadPoolpOnClone();
}
