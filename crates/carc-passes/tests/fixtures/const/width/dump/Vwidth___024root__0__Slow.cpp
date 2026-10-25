// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

VL_ATTR_COLD void Vwidth___024root___eval_static(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_static\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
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
}

VL_ATTR_COLD void Vwidth___024root___eval_initial(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_initial\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
VL_ATTR_COLD bool Vwidth___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in);

VL_ATTR_COLD bool Vwidth___024root___eval_stl(Vwidth___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_stl\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VstlExecute;
    // Body
    vlSelfRef.__VstlTriggered[0U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VstlTriggered[0U]) 
                                     | (::IData)((::IData)(firstIteration)));
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vwidth___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
    }
#endif
    __VstlExecute = Vwidth___024root___trigger_anySet__stl(vlSelfRef.__VstlTriggered);
    if (__VstlExecute) {
        {
            // Inlined CFunc: _eval_body__stl
            if ((((1ULL & vlSelfRef.__VstlTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _stl_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y1 = vlSelfRef.__VprimaryPorts.a1;
                    vlSelfRef.__VprimaryPorts.y33 = vlSelfRef.__VprimaryPorts.a33;
                    vlSelfRef.__VprimaryPorts.y64 = 
                        (0x000000000000001bULL + vlSelfRef.__VprimaryPorts.a64);
                    vlSelfRef.__VprimaryPorts.y65[0U] 
                        = (2U | vlSelfRef.__VprimaryPorts.a65[0U]);
                    vlSelfRef.__VprimaryPorts.y65[1U] 
                        = vlSelfRef.__VprimaryPorts.a65[1U];
                    vlSelfRef.__VprimaryPorts.y65[2U] 
                        = (1U | vlSelfRef.__VprimaryPorts.a65[2U]);
                    vlSelfRef.__VprimaryPorts.y128[0U] 
                        = (0x00000020U | vlSelfRef.__VprimaryPorts.b128[0U]);
                    vlSelfRef.__VprimaryPorts.y128[1U] 
                        = vlSelfRef.__VprimaryPorts.b128[1U];
                    vlSelfRef.__VprimaryPorts.y128[2U] 
                        = vlSelfRef.__VprimaryPorts.b128[2U];
                    vlSelfRef.__VprimaryPorts.y128[3U] 
                        = (0x00000010U | vlSelfRef.__VprimaryPorts.b128[3U]);
                    vlSelfRef.__VprimaryPorts.ys32 
                        = (vlSelfRef.__VprimaryPorts.s32 
                           + ((vlSelfRef.__VprimaryPorts.s32 
                               - (::IData)(0xfffffffcU)) 
                              + (- (- vlSelfRef.__VprimaryPorts.s32))));
                    vlSelfRef.__VprimaryPorts.ys64 
                        = ((vlSelfRef.__VprimaryPorts.s64 
                            + vlSelfRef.__VprimaryPorts.s64) 
                           - 8ULL);
                    vlSelfRef.__VprimaryPorts.y32 = 
                        ((vlSelfRef.__VprimaryPorts.a32 
                          + vlSelfRef.__VprimaryPorts.a32) 
                         + vlSelfRef.__VprimaryPorts.b32);
                }
            }
        }
    }
    return (__VstlExecute);
}

VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__stl(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_dump_triggers__stl\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vwidth___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__ico(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_dump_triggers__ico\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vwidth___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
#endif
}

VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__act(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_dump_triggers__act\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__nba(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_dump_triggers__nba\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__obs(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_dump_triggers__obs\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vwidth___024root___eval_dump_triggers__react(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_dump_triggers__react\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vwidth___024root___eval_final(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_final\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___dump_triggers__stl\n"); );
    // Body
    if ((1U & (~ (::IData)(Vwidth___024root___trigger_anySet__stl(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: Internal 'stl' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD bool Vwidth___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___trigger_anySet__stl\n"); );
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

bool Vwidth___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___dump_triggers__ico\n"); );
    // Body
    if ((1U & (~ (::IData)(Vwidth___024root___trigger_anySet__ico(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @( a1)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 1U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 1 is active: @( b1)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 2U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 2 is active: @( a32)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 3U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 3 is active: @( b32)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 4U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 4 is active: @( a33)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 5U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 5 is active: @( a64)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 6U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 6 is active: @( b64)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 7U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 7 is active: @( a65)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 8U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 8 is active: @( a128)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 9U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 9 is active: @( b128)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 0x0000000aU)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 10 is active: @( s32)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 0x0000000bU)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 11 is active: @( s64)\n");
    }
    if ((1U & (::IData)(triggers[1U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 64 is active: Internal 'ico' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vwidth___024root___ctor_var_reset(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___ctor_var_reset\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__VprimaryPorts.a1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 17885462169741112028ull);
    vlSelf->__VprimaryPorts.b1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16050357274486017748ull);
    vlSelf->__VprimaryPorts.a32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 8182655363289387084ull);
    vlSelf->__VprimaryPorts.b32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 512281595318465383ull);
    vlSelf->__VprimaryPorts.a33 = VL_SCOPED_RAND_RESET_Q(33, __VscopeHash, 1915482561778153632ull);
    vlSelf->__VprimaryPorts.a64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 10796914987831142057ull);
    vlSelf->__VprimaryPorts.b64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 9340292202783580658ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__VprimaryPorts.a65, __VscopeHash, 5501438157958543548ull);
    VL_SCOPED_RAND_RESET_W(128, vlSelf->__VprimaryPorts.a128, __VscopeHash, 10163693402374068050ull);
    VL_SCOPED_RAND_RESET_W(128, vlSelf->__VprimaryPorts.b128, __VscopeHash, 11024385638101049673ull);
    vlSelf->__VprimaryPorts.s32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 1957848296771695820ull);
    vlSelf->__VprimaryPorts.s64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 7430723157541203489ull);
    vlSelf->__VprimaryPorts.y1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 4698530864673795457ull);
    vlSelf->__VprimaryPorts.y32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 17527260596394710003ull);
    vlSelf->__VprimaryPorts.y33 = VL_SCOPED_RAND_RESET_Q(33, __VscopeHash, 10696599021340783812ull);
    vlSelf->__VprimaryPorts.y64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 13229954897142901561ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__VprimaryPorts.y65, __VscopeHash, 6152799911246850896ull);
    VL_SCOPED_RAND_RESET_W(128, vlSelf->__VprimaryPorts.y128, __VscopeHash, 8730375162094995075ull);
    vlSelf->__VprimaryPorts.ys32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 15134771404001987384ull);
    vlSelf->__VprimaryPorts.ys64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 4731764254787865698ull);
    vlSelf->__VstlTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VstlTriggered.data(), sizeof(vlSelf->__VstlTriggered[0]), 1);
    vlSelf->__VicoTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VicoTriggered.data(), sizeof(vlSelf->__VicoTriggered[0]), 2);
    vlSelf->__Vtrigprevexpr___TOP__a1__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b1__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__a32__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b32__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__a33__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__a64__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b64__0 = 0;
    VL_ZERO_RESET_W(65, vlSelf->__Vtrigprevexpr___TOP__a65__0);
    VL_ZERO_RESET_W(128, vlSelf->__Vtrigprevexpr___TOP__a128__0);
    VL_ZERO_RESET_W(128, vlSelf->__Vtrigprevexpr___TOP__b128__0);
    vlSelf->__Vtrigprevexpr___TOP__s32__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__s64__0 = 0;
    vlSelf->__VicoDidInit = 0;
}
