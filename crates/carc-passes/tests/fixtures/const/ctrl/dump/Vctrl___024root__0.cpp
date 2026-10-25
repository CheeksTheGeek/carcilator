// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

void Vctrl___024root___eval_sample(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_sample\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vctrl___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

bool Vctrl___024root___eval_ico(Vctrl___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_ico\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VicoExecute;
    // Body
    vlSelfRef.__VicoTriggered[1U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VicoTriggered[1U]) 
                                     | (::IData)((::IData)(firstIteration)));
    {
        // Inlined CFunc: _eval_triggers_vec__ico
        vlSelfRef.__VicoTriggered[0U] = (::QData)((::IData)(
                                                            (((((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)) 
                                                               << 3U) 
                                                              | (((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                  != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0)) 
                                                                 << 2U)) 
                                                             | ((((::IData)(vlSelfRef.__VprimaryPorts.sel) 
                                                                  != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__sel__0)) 
                                                                 << 1U) 
                                                                | ((::IData)(vlSelfRef.__VprimaryPorts.clk) 
                                                                   != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__clk__0))))));
        vlSelfRef.__Vtrigprevexpr___TOP__clk__0 = vlSelfRef.__VprimaryPorts.clk;
        vlSelfRef.__Vtrigprevexpr___TOP__sel__0 = vlSelfRef.__VprimaryPorts.sel;
        vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
        vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
        if (VL_UNLIKELY(((1U & (~ (::IData)(vlSelfRef.__VicoDidInit)))))) {
            vlSelfRef.__VicoDidInit = 1U;
            vlSelfRef.__VicoTriggered[0U] = (1ULL | vlSelfRef.__VicoTriggered[0U]);
            vlSelfRef.__VicoTriggered[0U] = (2ULL | vlSelfRef.__VicoTriggered[0U]);
            vlSelfRef.__VicoTriggered[0U] = (4ULL | vlSelfRef.__VicoTriggered[0U]);
            vlSelfRef.__VicoTriggered[0U] = (8ULL | vlSelfRef.__VicoTriggered[0U]);
        }
    }
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vctrl___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    __VicoExecute = Vctrl___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (__VicoExecute) {
        {
            // Inlined CFunc: _eval_body__ico
            if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y = vlSelfRef.__VprimaryPorts.a;
                    vlSelfRef.__VprimaryPorts.z = vlSelfRef.__VprimaryPorts.a;
                    vlSelfRef.__VprimaryPorts.w = vlSelfRef.__VprimaryPorts.a;
                }
            }
        }
    }
    return (__VicoExecute);
}

bool Vctrl___024root___eval_act(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_act\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vctrl___024root___eval_inact(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_inact\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vctrl___024root___eval_nba(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_nba\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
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
