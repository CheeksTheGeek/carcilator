// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Model implementation (design independent parts)

#include "Vparams__pch.h"

//============================================================
// Constructors

Vparams::Vparams(VerilatedContext* _vcontextp__, const char* _vcname__)
    : Vparams{_vcontextp__, _vcname__, true} {}

Vparams::Vparams(VerilatedContext* _vcontextp__, const char* _vcname__, bool _vcisRoot__)
    : VerilatedModel{*_vcontextp__}
    , vlSymsp{new Vparams__Syms(contextp(), this, _vcname__, _vcisRoot__)}
    , m_evalLoop{*this, /*convergeLimit:*/ 10000}
    , a{vlSymsp->vlInst.TOP.__VprimaryPorts.a}
    , y{vlSymsp->vlInst.TOP.__VprimaryPorts.y}
    , x{vlSymsp->vlInst.TOP.__VprimaryPorts.x}
    , z{vlSymsp->vlInst.TOP.__VprimaryPorts.z}
    , o{vlSymsp->vlInst.TOP.__VprimaryPorts.o}
    , rootp{&(vlSymsp->vlInst.TOP)}
{
    // Register model with the context
    contextp()->addModel(this);
}

Vparams::Vparams(const char* _vcname__)
    : Vparams(Verilated::threadContextp(), _vcname__)
{
}

//============================================================
// Destructor

Vparams::~Vparams() {
    delete vlSymsp;
}

//============================================================
// Evaluation function

#ifdef VL_DEBUG
void Vparams___024root___eval_debug_assertions(Vparams___024root* vlSelf);
#endif  // VL_DEBUG
VL_ATTR_COLD void Vparams___024root___eval_static(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_initial(Vparams___024root* vlSelf);
VL_ATTR_COLD bool Vparams___024root___eval_stl(Vparams___024root* vlSelf, ::CData/*0:0*/ firstIteration);
void Vparams___024root___eval_sample(Vparams___024root* vlSelf);
bool Vparams___024root___eval_ico(Vparams___024root* vlSelf, ::CData/*0:0*/ firstIteration);
bool Vparams___024root___eval_act(Vparams___024root* vlSelf);
bool Vparams___024root___eval_inact(Vparams___024root* vlSelf);
bool Vparams___024root___eval_nba(Vparams___024root* vlSelf);
bool Vparams___024root___eval_obs(Vparams___024root* vlSelf);
bool Vparams___024root___eval_react(Vparams___024root* vlSelf);
void Vparams___024root___eval_postponed(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_final(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__stl(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__ico(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__act(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__nba(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__obs(Vparams___024root* vlSelf);
VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__react(Vparams___024root* vlSelf);

void Vparams::eval_step() {
    VL_DEBUG_IF(VL_DBG_MSGF("+++++TOP Evaluate Vparams::eval_step\n"); );
    m_evalLoop.eval();
}

void Vparams::evalBegin() {
#ifdef VL_DEBUG
    // Debug assertions
    Vparams___024root___eval_debug_assertions(&(vlSymsp->vlInst.TOP));
#endif  // VL_DEBUG
    vlSymsp->__Vm_deleter.deleteAll();
}

void Vparams::evalEnd() {
    // Evaluate cleanup
    Verilated::endOfEval(vlSymsp->__Vm_evalMsgQp);
}

void Vparams::evalStatic() {
    Vparams___024root___eval_static(&(vlSymsp->vlInst.TOP));
}

void Vparams::evalInitial() {
    Vparams___024root___eval_initial(&(vlSymsp->vlInst.TOP));
}

bool Vparams::evalStl(bool firstIteration) {
    return Vparams___024root___eval_stl(&(vlSymsp->vlInst.TOP), firstIteration);
}

void Vparams::evalSample() {
    Vparams___024root___eval_sample(&(vlSymsp->vlInst.TOP));
}

bool Vparams::evalIco(bool firstIteration) {
    return Vparams___024root___eval_ico(&(vlSymsp->vlInst.TOP), firstIteration);
}

bool Vparams::evalAct() {
    return Vparams___024root___eval_act(&(vlSymsp->vlInst.TOP));
}

bool Vparams::evalInact() {
    return Vparams___024root___eval_inact(&(vlSymsp->vlInst.TOP));
}

bool Vparams::evalNba() {
    return Vparams___024root___eval_nba(&(vlSymsp->vlInst.TOP));
}

bool Vparams::evalObs() {
    return Vparams___024root___eval_obs(&(vlSymsp->vlInst.TOP));
}

bool Vparams::evalReact() {
    return Vparams___024root___eval_react(&(vlSymsp->vlInst.TOP));
}

void Vparams::evalPostponed() {
    Vparams___024root___eval_postponed(&(vlSymsp->vlInst.TOP));
}

void Vparams::evalFinal() {
    Vparams___024root___eval_final(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vparams::dumpTriggersStl() {
    Vparams___024root___eval_dump_triggers__stl(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vparams::dumpTriggersIco() {
    Vparams___024root___eval_dump_triggers__ico(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vparams::dumpTriggersAct() {
    Vparams___024root___eval_dump_triggers__act(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vparams::dumpTriggersNba() {
    Vparams___024root___eval_dump_triggers__nba(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vparams::dumpTriggersObs() {
    Vparams___024root___eval_dump_triggers__obs(&(vlSymsp->vlInst.TOP));
}

VL_ATTR_COLD void Vparams::dumpTriggersReact() {
    Vparams___024root___eval_dump_triggers__react(&(vlSymsp->vlInst.TOP));
}

//============================================================
// Events and timing
bool Vparams::eventsPending() { return false; }

uint64_t Vparams::nextTimeSlot() {
    VL_FATAL_MT(__FILE__, __LINE__, "", "No delays in the design");
    return 0;
}

//============================================================
// Utilities

const char* Vparams::name() const {
    return vlSymsp->name();
}

//============================================================
// Invoke final blocks

VL_ATTR_COLD void Vparams::final() {
    contextp()->executingFinal(true);
    evalFinal();
    contextp()->executingFinal(false);
}

//============================================================
// Implementations of abstract methods from VerilatedModel

const char* Vparams::hierName() const { return vlSymsp->name(); }
const char* Vparams::modelName() const { return "Vparams"; }
unsigned Vparams::threads() const { return 1; }
void Vparams::prepareClone() const { contextp()->prepareClone(); }
void Vparams::atClone() const {
    contextp()->threadPoolpOnClone();
}
