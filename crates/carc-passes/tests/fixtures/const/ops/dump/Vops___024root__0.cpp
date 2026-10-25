// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

void Vops___024root___eval_sample(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_sample\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vops___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vops___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

bool Vops___024root___eval_ico(Vops___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_ico\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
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
                                                            ((((((0U 
                                                                  != 
                                                                  (((vlSelfRef.__VprimaryPorts.x65[0U] 
                                                                     ^ vlSelfRef.__Vtrigprevexpr___TOP__x65__0[0U]) 
                                                                    | (vlSelfRef.__VprimaryPorts.x65[1U] 
                                                                       ^ vlSelfRef.__Vtrigprevexpr___TOP__x65__0[1U])) 
                                                                   | (vlSelfRef.__VprimaryPorts.x65[2U] 
                                                                      ^ vlSelfRef.__Vtrigprevexpr___TOP__x65__0[2U]))) 
                                                                 << 3U) 
                                                                | (((::IData)(vlSelfRef.__VprimaryPorts.d) 
                                                                    != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__d__0)) 
                                                                   << 2U)) 
                                                               | ((((::IData)(vlSelfRef.__VprimaryPorts.c) 
                                                                    != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__c__0)) 
                                                                   << 1U) 
                                                                  | (vlSelfRef.__VprimaryPorts.w 
                                                                     != vlSelfRef.__Vtrigprevexpr___TOP__w__0))) 
                                                              << 4U) 
                                                             | (((((::IData)(vlSelfRef.__VprimaryPorts.sb) 
                                                                   != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__sb__0)) 
                                                                  << 3U) 
                                                                 | (((::IData)(vlSelfRef.__VprimaryPorts.sa) 
                                                                     != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__sa__0)) 
                                                                    << 2U)) 
                                                                | ((((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                     != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)) 
                                                                    << 1U) 
                                                                   | ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                      != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0)))))));
        vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
        vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
        vlSelfRef.__Vtrigprevexpr___TOP__sa__0 = vlSelfRef.__VprimaryPorts.sa;
        vlSelfRef.__Vtrigprevexpr___TOP__sb__0 = vlSelfRef.__VprimaryPorts.sb;
        vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
        vlSelfRef.__Vtrigprevexpr___TOP__c__0 = vlSelfRef.__VprimaryPorts.c;
        vlSelfRef.__Vtrigprevexpr___TOP__d__0 = vlSelfRef.__VprimaryPorts.d;
        vlSelfRef.__Vtrigprevexpr___TOP__x65__0[0U] 
            = vlSelfRef.__VprimaryPorts.x65[0U];
        vlSelfRef.__Vtrigprevexpr___TOP__x65__0[1U] 
            = vlSelfRef.__VprimaryPorts.x65[1U];
        vlSelfRef.__Vtrigprevexpr___TOP__x65__0[2U] 
            = vlSelfRef.__VprimaryPorts.x65[2U];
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
        }
    }
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vops___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    __VicoExecute = Vops___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (__VicoExecute) {
        {
            // Inlined CFunc: _eval_body__ico
            if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y0 = vlSelfRef.__VprimaryPorts.a;
                    vlSelfRef.__VprimaryPorts.y2 = vlSelfRef.__VprimaryPorts.a;
                    vlSelfRef.__VprimaryPorts.y3 = 
                        (0x000000ffU & (- (- (::IData)(vlSelfRef.__VprimaryPorts.a))));
                    vlSelfRef.__VprimaryPorts.y5 = 
                        (0x1fU & (::IData)(vlSelfRef.__VprimaryPorts.a));
                    vlSelfRef.__VprimaryPorts.y6 = vlSelfRef.__VprimaryPorts.a;
                    vlSelfRef.__VprimaryPorts.y7 = 
                        (0x000000ffU & ((::IData)(1U) 
                                        + ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                           << 3U)));
                    vlSelfRef.__VprimaryPorts.y8 = 
                        (0x0000ffffU & (((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                         << 8U) | (::IData)(vlSelfRef.__VprimaryPorts.a)));
                }
            }
            if ((((0x0000000000000020ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__1
                    vlSelfRef.__VprimaryPorts.o8 = vlSelfRef.__VprimaryPorts.c;
                }
            }
            if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__2
                    vlSelfRef.__VprimaryPorts.ys0 = 
                        ((0x0000ff00U & ((- (::IData)(
                                                      (1U 
                                                       & ((::IData)(vlSelfRef.__VprimaryPorts.sa) 
                                                          >> 7U)))) 
                                         << 8U)) | (::IData)(vlSelfRef.__VprimaryPorts.sa));
                }
            }
            if ((((0x0000000000000080ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__3
                    ::VlWide<3>/*95:0*/ __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_2;
                    ::VlWide<3>/*95:0*/ __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_3;
                    __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_2[0U] = 0U;
                    __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_2[1U] = 0U;
                    __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_2[2U] = 1U;
                    VL_ADD_W(3, __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_3, __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_2, vlSelfRef.__VprimaryPorts.x65);
                    vlSelfRef.__VprimaryPorts.y65[0U] 
                        = __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_3[0U];
                    vlSelfRef.__VprimaryPorts.y65[1U] 
                        = __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_3[1U];
                    vlSelfRef.__VprimaryPorts.y65[2U] 
                        = (1U & __Vinline_0__eval_body__ico___Vinline_0__ico_comb__TOP__3___Vtemp_3[2U]);
                }
            }
            if ((((3ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__4
                    vlSelfRef.__VprimaryPorts.o6 = 
                        ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                         == (::IData)(vlSelfRef.__VprimaryPorts.b));
                    vlSelfRef.__VprimaryPorts.o7 = vlSelfRef.__VprimaryPorts.o6;
                }
            }
        }
    }
    return (__VicoExecute);
}

bool Vops___024root___eval_act(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_act\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vops___024root___eval_inact(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_inact\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vops___024root___eval_nba(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_nba\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vops___024root___eval_obs(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_obs\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vops___024root___eval_react(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_react\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vops___024root___eval_postponed(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_postponed\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

bool Vops___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___trigger_anySet__ico\n"); );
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
void Vops___024root___eval_debug_assertions(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_debug_assertions\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.c & 0xfeU)))) {
        Verilated::overWidthError("c");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.d & 0xfeU)))) {
        Verilated::overWidthError("d");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.x65[2U] 
                      & 0xfffffffeU)))) {
        Verilated::overWidthError("x65");
    }
}
#endif  // VL_DEBUG
