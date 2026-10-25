// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vconcat.h for the primary calling header

#include "Vconcat__pch.h"

VL_ATTR_COLD void Vconcat___024root___eval_static(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_static\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
    vlSelfRef.__Vtrigprevexpr___TOP__q__0 = vlSelfRef.__VprimaryPorts.q;
}

VL_ATTR_COLD void Vconcat___024root___eval_initial(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_initial\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vconcat___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
VL_ATTR_COLD bool Vconcat___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in);

VL_ATTR_COLD bool Vconcat___024root___eval_stl(Vconcat___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_stl\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VstlExecute;
    // Body
    vlSelfRef.__VstlTriggered[0U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VstlTriggered[0U]) 
                                     | (::IData)((::IData)(firstIteration)));
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vconcat___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
    }
#endif
    __VstlExecute = Vconcat___024root___trigger_anySet__stl(vlSelfRef.__VstlTriggered);
    if (__VstlExecute) {
        {
            // Inlined CFunc: _eval_body__stl
            if ((((1ULL & vlSelfRef.__VstlTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _stl_comb__TOP__0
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
                    vlSelfRef.__VprimaryPorts.y5 = 
                        ((0x1fffffffe0000000ULL & ((::QData)((::IData)(vlSelfRef.__VprimaryPorts.w)) 
                                                   << 0x0000001dU)) 
                         | ((::QData)((::IData)(vlSelfRef.__VprimaryPorts.w)) 
                            >> 3U));
                    vlSelfRef.__VprimaryPorts.y6 = 
                        (0x0000000fU & (vlSelfRef.__VprimaryPorts.w 
                                        >> 4U));
                    vlSelfRef.__VprimaryPorts.y1 = 
                        (((::IData)(vlSelfRef.__VprimaryPorts.a) 
                          << 8U) | (::IData)(vlSelfRef.__VprimaryPorts.b));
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
    return (__VstlExecute);
}

VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__stl(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_dump_triggers__stl\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vconcat___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vconcat___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__ico(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_dump_triggers__ico\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vconcat___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
#endif
}

VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__act(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_dump_triggers__act\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__nba(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_dump_triggers__nba\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__obs(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_dump_triggers__obs\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vconcat___024root___eval_dump_triggers__react(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_dump_triggers__react\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vconcat___024root___eval_final(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___eval_final\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vconcat___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___dump_triggers__stl\n"); );
    // Body
    if ((1U & (~ (::IData)(Vconcat___024root___trigger_anySet__stl(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: Internal 'stl' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD bool Vconcat___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___trigger_anySet__stl\n"); );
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

bool Vconcat___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vconcat___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___dump_triggers__ico\n"); );
    // Body
    if ((1U & (~ (::IData)(Vconcat___024root___trigger_anySet__ico(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @( a)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 1U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 1 is active: @( b)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 2U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 2 is active: @( w)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 3U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 3 is active: @( q)\n");
    }
    if ((1U & (::IData)(triggers[1U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 64 is active: Internal 'ico' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vconcat___024root___ctor_var_reset(Vconcat___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vconcat___024root___ctor_var_reset\n"); );
    Vconcat__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__VprimaryPorts.a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__VprimaryPorts.b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__VprimaryPorts.w = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 2482183445564601373ull);
    vlSelf->__VprimaryPorts.q = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 8861071527689086543ull);
    vlSelf->__VprimaryPorts.y1 = VL_SCOPED_RAND_RESET_I(16, __VscopeHash, 4698530864673795457ull);
    vlSelf->__VprimaryPorts.y2 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 5735368184179705075ull);
    vlSelf->__VprimaryPorts.y3 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 2157179890692761452ull);
    vlSelf->__VprimaryPorts.y4 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 7064989601339700406ull);
    vlSelf->__VprimaryPorts.y5 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 8625064187836389528ull);
    vlSelf->__VprimaryPorts.y6 = VL_SCOPED_RAND_RESET_I(4, __VscopeHash, 8404944756228925599ull);
    VL_SCOPED_RAND_RESET_W(96, vlSelf->__VprimaryPorts.y7, __VscopeHash, 782111197586084231ull);
    vlSelf->__VstlTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VstlTriggered.data(), sizeof(vlSelf->__VstlTriggered[0]), 1);
    vlSelf->__VicoTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VicoTriggered.data(), sizeof(vlSelf->__VicoTriggered[0]), 2);
    vlSelf->__Vtrigprevexpr___TOP__a__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__w__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__q__0 = 0;
    vlSelf->__VicoDidInit = 0;
}
