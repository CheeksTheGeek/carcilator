// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

void Vctrl___024root___eval_sample(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_sample\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vctrl___024root___eval_triggers_vec__ico(Vctrl___024root* vlSelf);
#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vctrl___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);
void Vctrl___024root___eval_body__ico(Vctrl___024root* vlSelf);

bool Vctrl___024root___eval_ico(Vctrl___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_ico\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGNBIT_QI(0U, vlSelfRef.__VicoTriggered[1U], firstIteration);
    Vctrl___024root___eval_triggers_vec__ico(vlSelf);
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vctrl___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    vlSelfRef.__VicoExecute = Vctrl___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (vlSelfRef.__VicoExecute) {
        Vctrl___024root___eval_body__ico(vlSelf);
    }
    return (vlSelfRef.__VicoExecute);
}

void Vctrl___024root___eval_triggers_vec__act(Vctrl___024root* vlSelf);
#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__act(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
void Vctrl___024root___trigger_orInto__act_vec_vec(::VlUnpacked<::QData/*63:0*/, 1> &out, const ::VlUnpacked<::QData/*63:0*/, 1> &in);

bool Vctrl___024root___eval_act(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_act\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    Vctrl___024root___eval_triggers_vec__act(vlSelf);
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vctrl___024root___dump_triggers__act(vlSelfRef.__VactTriggered, "act"s);
    }
#endif
    Vctrl___024root___trigger_orInto__act_vec_vec(vlSelfRef.__VnbaTriggered, vlSelfRef.__VactTriggered);
    return (0U);
}

bool Vctrl___024root___eval_inact(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_inact\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vctrl___024root___trigger_anySet__act(const ::VlUnpacked<::QData/*63:0*/, 1> &in);
void Vctrl___024root___eval_body__nba(Vctrl___024root* vlSelf);
void Vctrl___024root___trigger_clear__act(::VlUnpacked<::QData/*63:0*/, 1> &out);

bool Vctrl___024root___eval_nba(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_nba\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VnbaExecute = Vctrl___024root___trigger_anySet__act(vlSelfRef.__VnbaTriggered);
    if (vlSelfRef.__VnbaExecute) {
        Vctrl___024root___eval_body__nba(vlSelf);
        Vctrl___024root___trigger_clear__act(vlSelfRef.__VnbaTriggered);
    }
    return (vlSelfRef.__VnbaExecute);
}

bool Vctrl___024root___eval_obs(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_obs\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vctrl___024root___eval_react(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_react\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vctrl___024root___eval_postponed(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_postponed\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vctrl___024root___eval_triggers_vec__ico(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_triggers_vec__ico\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VicoTriggered[0U] = VL_EXTEND_QI(64,4, 
                                                 VL_CONCAT_III(4,2,2, 
                                                               VL_CONCAT_III(2,1,1, 
                                                                             ((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                              != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)), 
                                                                             ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                              != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0))), 
                                                               VL_CONCAT_III(2,1,1, 
                                                                             ((::IData)(vlSelfRef.__VprimaryPorts.sel) 
                                                                              != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__sel__0)), 
                                                                             ((::IData)(vlSelfRef.__VprimaryPorts.clk) 
                                                                              != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__clk__0)))));
    vlSelfRef.__Vtrigprevexpr___TOP__clk__0 = vlSelfRef.__VprimaryPorts.clk;
    vlSelfRef.__Vtrigprevexpr___TOP__sel__0 = vlSelfRef.__VprimaryPorts.sel;
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    if (VL_UNLIKELY(((1U & (~ (::IData)(vlSelfRef.__VicoDidInit)))))) {
        vlSelfRef.__VicoDidInit = 1U;
        VL_ASSIGNBIT_QO(0U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(1U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(2U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(3U, vlSelfRef.__VicoTriggered[0U]);
    }
}

bool Vctrl___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___trigger_anySet__ico\n"); );
    // Locals
    ::IData/*31:0*/ n;
    // Body
    n = 0U;
    do {
        if (in[n]) {
            return (1U);
        }
        n = ((::IData)(1U) + n);
    } while ((2U > n));
    return (0U);
}

void Vctrl_t___ico_comb__TOP__t__0(Vctrl_t* vlSelf);
void Vctrl_t___ico_comb__TOP__t__1(Vctrl_t* vlSelf);
void Vctrl_t___ico_comb__TOP__t__2(Vctrl_t* vlSelf);
void Vctrl_t___ico_comb__TOP__t__3(Vctrl_t* vlSelf);

void Vctrl___024root___eval_body__ico(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_body__ico\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vctrl_t___ico_comb__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
    if ((((8ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vctrl_t___ico_comb__TOP__t__1((&vlSymsp->vlInst.TOP__t));
    }
    if ((((2ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vctrl_t___ico_comb__TOP__t__2((&vlSymsp->vlInst.TOP__t));
    }
    if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vctrl_t___ico_comb__TOP__t__3((&vlSymsp->vlInst.TOP__t));
    }
}

void Vctrl___024root___eval_triggers_vec__act(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_triggers_vec__act\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VactTriggered[0U] = VL_EXTEND_QI(64,1, 
                                                 ((::IData)(vlSelfRef.__VprimaryPorts.clk) 
                                                  & (~ (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__clk__1))));
    vlSelfRef.__Vtrigprevexpr___TOP__clk__1 = vlSelfRef.__VprimaryPorts.clk;
}

bool Vctrl___024root___trigger_anySet__act(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___trigger_anySet__act\n"); );
    // Locals
    ::IData/*31:0*/ n;
    // Body
    n = 0U;
    do {
        if (in[n]) {
            return (1U);
        }
        n = ((::IData)(1U) + n);
    } while ((1U > n));
    return (0U);
}

void Vctrl_t___nba_sequent__TOP__t__0(Vctrl_t* vlSelf);

void Vctrl___024root___eval_body__nba(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_body__nba\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((1ULL & vlSelfRef.__VnbaTriggered[0U])) != 0ULL)) {
        Vctrl_t___nba_sequent__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
}

void Vctrl___024root___trigger_orInto__act_vec_vec(::VlUnpacked<::QData/*63:0*/, 1> &out, const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___trigger_orInto__act_vec_vec\n"); );
    // Locals
    ::IData/*31:0*/ n;
    ::QData/*63:0*/ __Vtemp_1;
    // Body
    n = 0U;
    do {
        __Vtemp_1 = (out[n] | in[n]);
        out[n] = __Vtemp_1;
        n = ((::IData)(1U) + n);
    } while ((0U >= n));
}

void Vctrl___024root___trigger_clear__act(::VlUnpacked<::QData/*63:0*/, 1> &out) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___trigger_clear__act\n"); );
    // Locals
    ::IData/*31:0*/ n;
    // Body
    n = 0U;
    do {
        out[n] = 0ULL;
        n = ((::IData)(1U) + n);
    } while ((1U > n));
}

#ifdef VL_DEBUG
void Vctrl___024root___eval_debug_assertions(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_debug_assertions\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.clk 
                      & 0xfeU)))) {
        Verilated::overWidthError("clk");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.sel 
                      & 0xfcU)))) {
        Verilated::overWidthError("sel");
    }
}
#endif  // VL_DEBUG
