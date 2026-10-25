// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

void Vbitop___024root___eval_sample(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_sample\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vbitop___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

bool Vbitop___024root___eval_ico(Vbitop___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_ico\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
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
                                                            (((((::IData)(vlSelfRef.__VprimaryPorts.r) 
                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__r__0)) 
                                                               << 6U) 
                                                              | ((((::IData)(vlSelfRef.__VprimaryPorts.q) 
                                                                   != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__q__0)) 
                                                                  << 5U) 
                                                                 | (((::IData)(vlSelfRef.__VprimaryPorts.p) 
                                                                     != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__p__0)) 
                                                                    << 4U))) 
                                                             | ((((vlSelfRef.__VprimaryPorts.w 
                                                                   != vlSelfRef.__Vtrigprevexpr___TOP__w__0) 
                                                                  << 3U) 
                                                                 | (((::IData)(vlSelfRef.__VprimaryPorts.c) 
                                                                     != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__c__0)) 
                                                                    << 2U)) 
                                                                | ((((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                     != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)) 
                                                                    << 1U) 
                                                                   | ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                      != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0)))))));
        vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
        vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
        vlSelfRef.__Vtrigprevexpr___TOP__c__0 = vlSelfRef.__VprimaryPorts.c;
        vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
        vlSelfRef.__Vtrigprevexpr___TOP__p__0 = vlSelfRef.__VprimaryPorts.p;
        vlSelfRef.__Vtrigprevexpr___TOP__q__0 = vlSelfRef.__VprimaryPorts.q;
        vlSelfRef.__Vtrigprevexpr___TOP__r__0 = vlSelfRef.__VprimaryPorts.r;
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
        }
    }
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vbitop___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    __VicoExecute = Vbitop___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (__VicoExecute) {
        {
            // Inlined CFunc: _eval_body__ico
            if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.o2 = 
                        (0x0000000fU == (0x0000000fU 
                                         & (::IData)(vlSelfRef.__VprimaryPorts.a)));
                }
            }
            if ((((3ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__1
                    vlSelfRef.__VprimaryPorts.o4 = 
                        (1U & (((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                >> 1U) ^ ((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                          >> 3U)));
                    vlSelfRef.__VprimaryPorts.o5 = (::IData)(
                                                             ((0x5aU 
                                                               == (::IData)(vlSelfRef.__VprimaryPorts.a)) 
                                                              & (6U 
                                                                 == 
                                                                 (6U 
                                                                  & (::IData)(vlSelfRef.__VprimaryPorts.b)))));
                }
            }
            if ((((7ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__2
                    vlSelfRef.__VprimaryPorts.o1 = 
                        (1U & ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                               & ((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                  | (::IData)(vlSelfRef.__VprimaryPorts.c))));
                }
            }
            if ((((0x0000000000000013ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__3
                    vlSelfRef.__VprimaryPorts.o6 = 
                        (1U & ((::IData)(vlSelfRef.__VprimaryPorts.p) 
                               ^ (VL_REDXOR_32((0x0fU 
                                                & (::IData)(vlSelfRef.__VprimaryPorts.a))) 
                                  ^ ((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                     >> 7U))));
                }
            }
            if ((((0x0000000000000078ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__4
                    vlSelfRef.__VprimaryPorts.o7 = 
                        ((((::IData)(vlSelfRef.__VprimaryPorts.p) 
                           & (0x8000000000000003ULL 
                              == (0x8000000000000007ULL 
                                  & vlSelfRef.__VprimaryPorts.w))) 
                          & (::IData)(vlSelfRef.__VprimaryPorts.q)) 
                         & (::IData)(vlSelfRef.__VprimaryPorts.r));
                }
            }
        }
    }
    return (__VicoExecute);
}

bool Vbitop___024root___eval_act(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_act\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vbitop___024root___eval_inact(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_inact\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vbitop___024root___eval_nba(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_nba\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vbitop___024root___eval_obs(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_obs\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vbitop___024root___eval_react(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_react\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vbitop___024root___eval_postponed(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_postponed\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

bool Vbitop___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___trigger_anySet__ico\n"); );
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
void Vbitop___024root___eval_debug_assertions(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_debug_assertions\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.p & 0xfeU)))) {
        Verilated::overWidthError("p");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.q & 0xfeU)))) {
        Verilated::overWidthError("q");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.r & 0xfeU)))) {
        Verilated::overWidthError("r");
    }
}
#endif  // VL_DEBUG
