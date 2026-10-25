// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vops__pch.h"

//============================================================
// Constructors

Vops::Vops(VerilatedContext* _vcontextp__, const char* _vcname__)
    : Vops{_vcontextp__, _vcname__, true} {}

Vops::Vops(VerilatedContext* _vcontextp__, const char* _vcname__, bool _vcisRoot__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vops__Syms(contextp(), this, _vcname__, _vcisRoot__)}
    , m_evalLoop{*this, /*convergeLimit:*/ 10000}
    , a{vlSymsp->vlInst.TOP.__VprimaryPorts.a}
    , b{vlSymsp->vlInst.TOP.__VprimaryPorts.b}
    , sa{vlSymsp->vlInst.TOP.__VprimaryPorts.sa}
    , sb{vlSymsp->vlInst.TOP.__VprimaryPorts.sb}
    , w{vlSymsp->vlInst.TOP.__VprimaryPorts.w}
    , c{vlSymsp->vlInst.TOP.__VprimaryPorts.c}
    , d{vlSymsp->vlInst.TOP.__VprimaryPorts.d}
    , x65{vlSymsp->vlInst.TOP.__VprimaryPorts.x65}
    , y0{vlSymsp->vlInst.TOP.__VprimaryPorts.y0}
    , y1{vlSymsp->vlInst.TOP.__VprimaryPorts.y1}
    , y2{vlSymsp->vlInst.TOP.__VprimaryPorts.y2}
    , y3{vlSymsp->vlInst.TOP.__VprimaryPorts.y3}
    , y4{vlSymsp->vlInst.TOP.__VprimaryPorts.y4}
    , y5{vlSymsp->vlInst.TOP.__VprimaryPorts.y5}
    , y6{vlSymsp->vlInst.TOP.__VprimaryPorts.y6}
    , y7{vlSymsp->vlInst.TOP.__VprimaryPorts.y7}
    , y8{vlSymsp->vlInst.TOP.__VprimaryPorts.y8}
    , o0{vlSymsp->vlInst.TOP.__VprimaryPorts.o0}
    , o1{vlSymsp->vlInst.TOP.__VprimaryPorts.o1}
    , o2{vlSymsp->vlInst.TOP.__VprimaryPorts.o2}
    , o3{vlSymsp->vlInst.TOP.__VprimaryPorts.o3}
    , o4{vlSymsp->vlInst.TOP.__VprimaryPorts.o4}
    , o5{vlSymsp->vlInst.TOP.__VprimaryPorts.o5}
    , o6{vlSymsp->vlInst.TOP.__VprimaryPorts.o6}
    , o7{vlSymsp->vlInst.TOP.__VprimaryPorts.o7}
    , o8{vlSymsp->vlInst.TOP.__VprimaryPorts.o8}
    , o9{vlSymsp->vlInst.TOP.__VprimaryPorts.o9}
    , ys0{vlSymsp->vlInst.TOP.__VprimaryPorts.ys0}
    , y65{vlSymsp->vlInst.TOP.__VprimaryPorts.y65}
    , __PVT__t{vlSymsp->vlInst.TOP.__PVT__t}
    , __PVT____024unit{vlSymsp->vlInst.TOP.__PVT____024unit}
    , rootp{&(vlSymsp->vlInst.TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vops::Vops(const char* _vcname__)
    : Vops(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vops::~Vops() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vops___024root___eval_debug_assertions(Vops___024root* vlSelf);
#endif  // VL_DEBUG
VL_ATTR_COLD void Vops___024root___eval_static(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_initial(Vops___024root* vlSelf);
VL_ATTR_COLD bool Vops___024root___eval_stl(Vops___024root* vlSelf, ::CData/*0:0*/ firstIteration);
void Vops___024root___eval_sample(Vops___024root* vlSelf);
bool Vops___024root___eval_ico(Vops___024root* vlSelf, ::CData/*0:0*/ firstIteration);
bool Vops___024root___eval_act(Vops___024root* vlSelf);
bool Vops___024root___eval_inact(Vops___024root* vlSelf);
bool Vops___024root___eval_nba(Vops___024root* vlSelf);
bool Vops___024root___eval_obs(Vops___024root* vlSelf);
bool Vops___024root___eval_react(Vops___024root* vlSelf);
void Vops___024root___eval_postponed(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_final(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_dump_triggers__stl(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_dump_triggers__ico(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_dump_triggers__act(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_dump_triggers__nba(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_dump_triggers__obs(Vops___024root* vlSelf);
VL_ATTR_COLD void Vops___024root___eval_dump_triggers__react(Vops___024root* vlSelf);

void Vops::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vops::eval_step\n"); );
    m_evalLoop.eval();
}

void Vops::evalBegin() {
#ifdef VL_DEBUG
    // Debug assertions
    Vops___024root___eval_debug_assertions(&(vlSymsp->vlInst.TOP));
#endif  // VL_DEBUG
    vlSymsp->__Vm_deleter.deleteAll();
}

void Vops::evalEnd() {
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

void Vops::evalStatic() {
    Vops___024root___eval_static(&(vlSymsp->vlInst.TOP));
}

void Vops::evalInitial() {
    Vops___024root___eval_initial(&(vlSymsp->vlInst.TOP));
}

bool Vops::evalStl(bool firstIteration) {
    return Vops___024root___eval_stl(&(vlSymsp->vlInst.TOP), firstIteration);
}

void Vops::evalSample() {
    Vops___024root___eval_sample(&(vlSymsp->vlInst.TOP));
}

bool Vops::evalIco(bool firstIteration) {
    return Vops___024root___eval_ico(&(vlSymsp->vlInst.TOP), firstIteration);
}

bool Vops::evalAct() {
    return Vops___024root___eval_act(&(vlSymsp->vlInst.TOP));
}

bool Vops::evalInact() {
    return Vops___024root___eval_inact(&(vlSymsp->vlInst.TOP));
}

bool Vops::evalNba() {
    return Vops___024root___eval_nba(&(vlSymsp->vlInst.TOP));
}

bool Vops::evalObs() {
    return Vops___024root___eval_obs(&(vlSymsp->vlInst.TOP));
}

bool Vops::evalReact() {
    return Vops___024root___eval_react(&(vlSymsp->vlInst.TOP));
}

void Vops::evalPostponed() {
    Vops___024root___eval_postponed(&(vlSymsp->vlInst.TOP));
}

void Vops::evalFinal() {
    Vops___024root___eval_final(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vops::dumpTriggersStl() {
    Vops___024root___eval_dump_triggers__stl(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vops::dumpTriggersIco() {
    Vops___024root___eval_dump_triggers__ico(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vops::dumpTriggersAct() {
    Vops___024root___eval_dump_triggers__act(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vops::dumpTriggersNba() {
    Vops___024root___eval_dump_triggers__nba(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vops::dumpTriggersObs() {
    Vops___024root___eval_dump_triggers__obs(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vops::dumpTriggersReact() {
    Vops___024root___eval_dump_triggers__react(&(vlSymsp->vlInst.TOP));
}

//============================================================
// Events and timing
bool Vops::eventsPending() { return false; }

uint64_t Vops::nextTimeSlot() {
    VL_FATAL_MT(__FILE__, __LINE__, "", "No delays in the design");
    return 0;
}

//============================================================
// Utilities

const char* Vops::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

VL_ATTR_COLD void Vops::final() {
    contextp()->executingFinal(true);
    evalFinal();
    contextp()->executingFinal(false);
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vops::hierName() const { return vlSymsp->name(); }
const char* Vops::modelName() const { return "Vops"; }
unsigned Vops::threads() const { return 1; }
void Vops::prepareClone() const { contextp()->prepareClone(); }
void Vops::atClone() const {
    contextp()->threadPoolpOnClone();
}
