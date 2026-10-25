// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vconcat.h for the primary calling header

#include "Vconcat__pch.h"

void Vconcat___024root___eval_sample(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_sample\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vconcat___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vconcat___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

bool Vconcat___024root___eval_ico(Vconcat___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_ico\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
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
                                                            ((((vlSelfRef.__VprimaryPorts.q 
                                                                != vlSelfRef.__Vtrigprevexpr___TOP__q__0) 
                                                               << 3U) 
                                                              | ((vlSelfRef.__VprimaryPorts.w 
                                                                  != vlSelfRef.__Vtrigprevexpr___TOP__w__0) 
                                                                 << 2U)) 
                                                             | ((((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                  != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)) 
                                                                 << 1U) 
                                                                | ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                   != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0))))));
        vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
        vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
        vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
        vlSelfRef.__Vtrigprevexpr___TOP__q__0 = vlSelfRef.__VprimaryPorts.q;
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
        Vconcat___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    __VicoExecute = Vconcat___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (__VicoExecute) {
        {
            // Inlined CFunc: _eval_body__ico
            if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y2 = 
                        ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                         << 0x00000010U);
                    vlSelfRef.__VprimaryPorts.y3 = 
                        ((0x0000003cU & ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                         << 2U)) | 
                         (3U & ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                >> 6U)));
                    vlSelfRef.__VprimaryPorts.y4 = 
                        (1U & (::IData)(vlSelfRef.__VprimaryPorts.a));
                }
            }
            if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__1
                    vlSelfRef.__VprimaryPorts.y5 = 
                        ((0x1fffffffe0000000ULL & ((::QData)((::IData)(vlSelfRef.__VprimaryPorts.w)) 
                                                   << 0x0000001dU)) 
                         | ((::QData)((::IData)(vlSelfRef.__VprimaryPorts.w)) 
                            >> 3U));
                    vlSelfRef.__VprimaryPorts.y6 = 
                        (0x0000000fU & (vlSelfRef.__VprimaryPorts.w 
                                        >> 4U));
                }
            }
            if ((((3ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__2
                    vlSelfRef.__VprimaryPorts.y1 = 
                        (((::IData)(vlSelfRef.__VprimaryPorts.a) 
                          << 8U) | (::IData)(vlSelfRef.__VprimaryPorts.b));
                }
            }
            if ((((0x000000000000000cULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__3
                    vlSelfRef.__VprimaryPorts.y7[0U] 
                        = (::IData)((vlSelfRef.__VprimaryPorts.q 
                                     >> 0x00000020U));
                    vlSelfRef.__VprimaryPorts.y7[1U] 
                        = (::IData)((::QData)((::IData)(vlSelfRef.__VprimaryPorts.w)));
                    vlSelfRef.__VprimaryPorts.y7[2U] 
                        = (::IData)(((::QData)((::IData)(vlSelfRef.__VprimaryPorts.w)) 
                                     >> 0x00000020U));
                }
            }
        }
    }
    return (__VicoExecute);
}

bool Vconcat___024root___eval_act(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_act\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vconcat___024root___eval_inact(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_inact\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vconcat___024root___eval_nba(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_nba\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vconcat___024root___eval_obs(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_obs\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vconcat___024root___eval_react(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_react\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vconcat___024root___eval_postponed(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_postponed\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

bool Vconcat___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___trigger_anySet__ico\n"); );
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
void Vconcat___024root___eval_debug_assertions(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_debug_assertions\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}
#endif  // VL_DEBUG
