// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

void Vwidth___024root___eval_sample(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_sample\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vwidth___024root___eval_triggers_vec__ico(Vwidth___024root* vlSelf);
#ifdef VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vwidth___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

bool Vwidth___024root___eval_ico(Vwidth___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_ico\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VicoExecute;
    // Body
    vlSelfRef.__VicoTriggered[1U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VicoTriggered[1U]) 
                                     | (::IData)((::IData)(firstIteration)));
    Vwidth___024root___eval_triggers_vec__ico(vlSelf);
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vwidth___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    __VicoExecute = Vwidth___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (__VicoExecute) {
        {
            // Inlined CFunc: _eval_body__ico
            if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y1 = vlSelfRef.__VprimaryPorts.a1;
                }
            }
            if ((((0x0000000000000010ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__1
                    vlSelfRef.__VprimaryPorts.y33 = vlSelfRef.__VprimaryPorts.a33;
                }
            }
            if ((((0x0000000000000020ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__2
                    vlSelfRef.__VprimaryPorts.y64 = 
                        (0x000000000000001bULL + vlSelfRef.__VprimaryPorts.a64);
                }
            }
            if ((((0x0000000000000080ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__3
                    vlSelfRef.__VprimaryPorts.y65[0U] 
                        = (2U | vlSelfRef.__VprimaryPorts.a65[0U]);
                    vlSelfRef.__VprimaryPorts.y65[1U] 
                        = vlSelfRef.__VprimaryPorts.a65[1U];
                    vlSelfRef.__VprimaryPorts.y65[2U] 
                        = (1U | vlSelfRef.__VprimaryPorts.a65[2U]);
                }
            }
            if ((((0x0000000000000200ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__4
                    vlSelfRef.__VprimaryPorts.y128[0U] 
                        = (0x00000020U | vlSelfRef.__VprimaryPorts.b128[0U]);
                    vlSelfRef.__VprimaryPorts.y128[1U] 
                        = vlSelfRef.__VprimaryPorts.b128[1U];
                    vlSelfRef.__VprimaryPorts.y128[2U] 
                        = vlSelfRef.__VprimaryPorts.b128[2U];
                    vlSelfRef.__VprimaryPorts.y128[3U] 
                        = (0x00000010U | vlSelfRef.__VprimaryPorts.b128[3U]);
                }
            }
            if ((((0x0000000000000400ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__5
                    vlSelfRef.__VprimaryPorts.ys32 
                        = (vlSelfRef.__VprimaryPorts.s32 
                           + ((vlSelfRef.__VprimaryPorts.s32 
                               - (::IData)(0xfffffffcU)) 
                              + (- (- vlSelfRef.__VprimaryPorts.s32))));
                }
            }
            if ((((0x0000000000000800ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__6
                    vlSelfRef.__VprimaryPorts.ys64 
                        = ((vlSelfRef.__VprimaryPorts.s64 
                            + vlSelfRef.__VprimaryPorts.s64) 
                           - 8ULL);
                }
            }
            if ((((0x000000000000000cULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__7
                    vlSelfRef.__VprimaryPorts.y32 = 
                        ((vlSelfRef.__VprimaryPorts.a32 
                          + vlSelfRef.__VprimaryPorts.a32) 
                         + vlSelfRef.__VprimaryPorts.b32);
                }
            }
        }
    }
    return (__VicoExecute);
}

bool Vwidth___024root___eval_act(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_act\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_inact(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_inact\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_nba(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_nba\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_obs(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_obs\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_react(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_react\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vwidth___024root___eval_postponed(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_postponed\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vwidth___024root___eval_triggers_vec__ico(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_triggers_vec__ico\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VicoTriggered[0U] = (::QData)((::IData)(
                                                        ((((((vlSelfRef.__VprimaryPorts.s64 
                                                              != vlSelfRef.__Vtrigprevexpr___TOP__s64__0) 
                                                             << 3U) 
                                                            | ((vlSelfRef.__VprimaryPorts.s32 
                                                                != vlSelfRef.__Vtrigprevexpr___TOP__s32__0) 
                                                               << 2U)) 
                                                           | (((0U 
                                                                != 
                                                                ((((vlSelfRef.__VprimaryPorts.b128[0U] 
                                                                    ^ vlSelfRef.__Vtrigprevexpr___TOP__b128__0[0U]) 
                                                                   | (vlSelfRef.__VprimaryPorts.b128[1U] 
                                                                      ^ vlSelfRef.__Vtrigprevexpr___TOP__b128__0[1U])) 
                                                                  | (vlSelfRef.__VprimaryPorts.b128[2U] 
                                                                     ^ vlSelfRef.__Vtrigprevexpr___TOP__b128__0[2U])) 
                                                                 | (vlSelfRef.__VprimaryPorts.b128[3U] 
                                                                    ^ vlSelfRef.__Vtrigprevexpr___TOP__b128__0[3U]))) 
                                                               << 1U) 
                                                              | (0U 
                                                                 != 
                                                                 ((((vlSelfRef.__VprimaryPorts.a128[0U] 
                                                                     ^ vlSelfRef.__Vtrigprevexpr___TOP__a128__0[0U]) 
                                                                    | (vlSelfRef.__VprimaryPorts.a128[1U] 
                                                                       ^ vlSelfRef.__Vtrigprevexpr___TOP__a128__0[1U])) 
                                                                   | (vlSelfRef.__VprimaryPorts.a128[2U] 
                                                                      ^ vlSelfRef.__Vtrigprevexpr___TOP__a128__0[2U])) 
                                                                  | (vlSelfRef.__VprimaryPorts.a128[3U] 
                                                                     ^ vlSelfRef.__Vtrigprevexpr___TOP__a128__0[3U]))))) 
                                                          << 8U) 
                                                         | ((((((0U 
                                                                 != 
                                                                 (((vlSelfRef.__VprimaryPorts.a65[0U] 
                                                                    ^ vlSelfRef.__Vtrigprevexpr___TOP__a65__0[0U]) 
                                                                   | (vlSelfRef.__VprimaryPorts.a65[1U] 
                                                                      ^ vlSelfRef.__Vtrigprevexpr___TOP__a65__0[1U])) 
                                                                  | (vlSelfRef.__VprimaryPorts.a65[2U] 
                                                                     ^ vlSelfRef.__Vtrigprevexpr___TOP__a65__0[2U]))) 
                                                                << 3U) 
                                                               | ((vlSelfRef.__VprimaryPorts.b64 
                                                                   != vlSelfRef.__Vtrigprevexpr___TOP__b64__0) 
                                                                  << 2U)) 
                                                              | (((vlSelfRef.__VprimaryPorts.a64 
                                                                   != vlSelfRef.__Vtrigprevexpr___TOP__a64__0) 
                                                                  << 1U) 
                                                                 | (vlSelfRef.__VprimaryPorts.a33 
                                                                    != vlSelfRef.__Vtrigprevexpr___TOP__a33__0))) 
                                                             << 4U) 
                                                            | ((((vlSelfRef.__VprimaryPorts.b32 
                                                                  != vlSelfRef.__Vtrigprevexpr___TOP__b32__0) 
                                                                 << 3U) 
                                                                | ((vlSelfRef.__VprimaryPorts.a32 
                                                                    != vlSelfRef.__Vtrigprevexpr___TOP__a32__0) 
                                                                   << 2U)) 
                                                               | ((((::IData)(vlSelfRef.__VprimaryPorts.b1) 
                                                                    != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b1__0)) 
                                                                   << 1U) 
                                                                  | ((::IData)(vlSelfRef.__VprimaryPorts.a1) 
                                                                     != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a1__0))))))));
    vlSelfRef.__Vtrigprevexpr___TOP__a1__0 = vlSelfRef.__VprimaryPorts.a1;
    vlSelfRef.__Vtrigprevexpr___TOP__b1__0 = vlSelfRef.__VprimaryPorts.b1;
    vlSelfRef.__Vtrigprevexpr___TOP__a32__0 = vlSelfRef.__VprimaryPorts.a32;
    vlSelfRef.__Vtrigprevexpr___TOP__b32__0 = vlSelfRef.__VprimaryPorts.b32;
    vlSelfRef.__Vtrigprevexpr___TOP__a33__0 = vlSelfRef.__VprimaryPorts.a33;
    vlSelfRef.__Vtrigprevexpr___TOP__a64__0 = vlSelfRef.__VprimaryPorts.a64;
    vlSelfRef.__Vtrigprevexpr___TOP__b64__0 = vlSelfRef.__VprimaryPorts.b64;
    vlSelfRef.__Vtrigprevexpr___TOP__a65__0[0U] = vlSelfRef.__VprimaryPorts.a65[0U];
    vlSelfRef.__Vtrigprevexpr___TOP__a65__0[1U] = vlSelfRef.__VprimaryPorts.a65[1U];
    vlSelfRef.__Vtrigprevexpr___TOP__a65__0[2U] = vlSelfRef.__VprimaryPorts.a65[2U];
    vlSelfRef.__Vtrigprevexpr___TOP__a128__0[0U] = vlSelfRef.__VprimaryPorts.a128[0U];
    vlSelfRef.__Vtrigprevexpr___TOP__a128__0[1U] = vlSelfRef.__VprimaryPorts.a128[1U];
    vlSelfRef.__Vtrigprevexpr___TOP__a128__0[2U] = vlSelfRef.__VprimaryPorts.a128[2U];
    vlSelfRef.__Vtrigprevexpr___TOP__a128__0[3U] = vlSelfRef.__VprimaryPorts.a128[3U];
    vlSelfRef.__Vtrigprevexpr___TOP__b128__0[0U] = vlSelfRef.__VprimaryPorts.b128[0U];
    vlSelfRef.__Vtrigprevexpr___TOP__b128__0[1U] = vlSelfRef.__VprimaryPorts.b128[1U];
    vlSelfRef.__Vtrigprevexpr___TOP__b128__0[2U] = vlSelfRef.__VprimaryPorts.b128[2U];
    vlSelfRef.__Vtrigprevexpr___TOP__b128__0[3U] = vlSelfRef.__VprimaryPorts.b128[3U];
    vlSelfRef.__Vtrigprevexpr___TOP__s32__0 = vlSelfRef.__VprimaryPorts.s32;
    vlSelfRef.__Vtrigprevexpr___TOP__s64__0 = vlSelfRef.__VprimaryPorts.s64;
    if (VL_UNLIKELY(((1U & (~ (::IData)(vlSelfRef.__VicoDidInit)))))) {
        vlSelfRef.__VicoDidInit = 1U;
        vlSelfRef.__VicoTriggered[0U] = (1ULL | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (2ULL | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (4ULL | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (8ULL | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000010ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000020ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000040ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000080ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000100ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000200ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000400ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
        vlSelfRef.__VicoTriggered[0U] = (0x0000000000000800ULL 
                                         | vlSelfRef.__VicoTriggered[0U]);
    }
}

bool Vwidth___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___trigger_anySet__ico\n"); );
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
void Vwidth___024root___eval_debug_assertions(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_debug_assertions\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a1 
                      & 0xfeU)))) {
        Verilated::overWidthError("a1");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.b1 
                      & 0xfeU)))) {
        Verilated::overWidthError("b1");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a33 
                      & 0ULL)))) {
        Verilated::overWidthError("a33");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a65[2U] 
                      & 0xfffffffeU)))) {
        Verilated::overWidthError("a65");
    }
}
#endif  // VL_DEBUG
