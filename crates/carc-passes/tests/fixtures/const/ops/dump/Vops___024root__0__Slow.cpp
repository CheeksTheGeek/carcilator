// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

VL_ATTR_COLD void Vops___024root___eval_static(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_static\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    vlSelfRef.__Vtrigprevexpr___TOP__sa__0 = vlSelfRef.__VprimaryPorts.sa;
    vlSelfRef.__Vtrigprevexpr___TOP__sb__0 = vlSelfRef.__VprimaryPorts.sb;
    vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
    vlSelfRef.__Vtrigprevexpr___TOP__c__0 = vlSelfRef.__VprimaryPorts.c;
    vlSelfRef.__Vtrigprevexpr___TOP__d__0 = vlSelfRef.__VprimaryPorts.d;
    vlSelfRef.__Vtrigprevexpr___TOP__x65__0[0U] = vlSelfRef.__VprimaryPorts.x65[0U];
    vlSelfRef.__Vtrigprevexpr___TOP__x65__0[1U] = vlSelfRef.__VprimaryPorts.x65[1U];
    vlSelfRef.__Vtrigprevexpr___TOP__x65__0[2U] = vlSelfRef.__VprimaryPorts.x65[2U];
}

VL_ATTR_COLD void Vops___024root___eval_initial(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_initial\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    {
        // Inlined CFunc: _eval_initial__TOP
        vlSelfRef.__VprimaryPorts.o9 = 0U;
        vlSelfRef.__VprimaryPorts.y1 = 0U;
        vlSelfRef.__VprimaryPorts.y4 = 0U;
        vlSelfRef.__VprimaryPorts.o0 = 1U;
        vlSelfRef.__VprimaryPorts.o1 = 0U;
        vlSelfRef.__VprimaryPorts.o2 = 1U;
        vlSelfRef.__VprimaryPorts.o3 = 0U;
        vlSelfRef.__VprimaryPorts.o4 = 1U;
        vlSelfRef.__VprimaryPorts.o5 = 0U;
    }
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vops___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
VL_ATTR_COLD bool Vops___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in);

VL_ATTR_COLD bool Vops___024root___eval_stl(Vops___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_stl\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VstlExecute;
    // Body
    vlSelfRef.__VstlTriggered[0U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VstlTriggered[0U]) 
                                     | (::IData)((::IData)(firstIteration)));
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vops___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
    }
#endif
    __VstlExecute = Vops___024root___trigger_anySet__stl(vlSelfRef.__VstlTriggered);
    if (__VstlExecute) {
        {
            // Inlined CFunc: _eval_body__stl
            if ((((1ULL & vlSelfRef.__VstlTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _stl_comb__TOP__0
                    ::VlWide<3>/*95:0*/ __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_2;
                    ::VlWide<3>/*95:0*/ __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_3;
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
                    vlSelfRef.__VprimaryPorts.o8 = vlSelfRef.__VprimaryPorts.c;
                    vlSelfRef.__VprimaryPorts.ys0 = 
                        ((0x0000ff00U & ((- (::IData)(
                                                      (1U 
                                                       & ((::IData)(vlSelfRef.__VprimaryPorts.sa) 
                                                          >> 7U)))) 
                                         << 8U)) | (::IData)(vlSelfRef.__VprimaryPorts.sa));
                    __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_2[0U] = 0U;
                    __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_2[1U] = 0U;
                    __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_2[2U] = 1U;
                    VL_ADD_W(3, __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_3, __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_2, vlSelfRef.__VprimaryPorts.x65);
                    vlSelfRef.__VprimaryPorts.y65[0U] 
                        = __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_3[0U];
                    vlSelfRef.__VprimaryPorts.y65[1U] 
                        = __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_3[1U];
                    vlSelfRef.__VprimaryPorts.y65[2U] 
                        = (1U & __Vinline_0__eval_body__stl___Vinline_0__stl_comb__TOP__0___Vtemp_3[2U]);
                    vlSelfRef.__VprimaryPorts.o6 = 
                        ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                         == (::IData)(vlSelfRef.__VprimaryPorts.b));
                    vlSelfRef.__VprimaryPorts.o7 = vlSelfRef.__VprimaryPorts.o6;
                }
            }
        }
    }
    return (__VstlExecute);
}

VL_ATTR_COLD void Vops___024root___eval_dump_triggers__stl(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_dump_triggers__stl\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vops___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vops___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vops___024root___eval_dump_triggers__ico(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_dump_triggers__ico\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vops___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
#endif
}

VL_ATTR_COLD void Vops___024root___eval_dump_triggers__act(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_dump_triggers__act\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vops___024root___eval_dump_triggers__nba(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_dump_triggers__nba\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vops___024root___eval_dump_triggers__obs(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_dump_triggers__obs\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vops___024root___eval_dump_triggers__react(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_dump_triggers__react\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vops___024root___eval_final(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_final\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vops___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___dump_triggers__stl\n"); );
    // Body
    if ((1U & (~ (::IData)(Vops___024root___trigger_anySet__stl(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: Internal 'stl' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD bool Vops___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___trigger_anySet__stl\n"); );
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

bool Vops___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vops___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___dump_triggers__ico\n"); );
    // Body
    if ((1U & (~ (::IData)(Vops___024root___trigger_anySet__ico(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @( a)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 1U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 1 is active: @( b)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 2U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 2 is active: @( sa)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 3U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 3 is active: @( sb)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 4U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 4 is active: @( w)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 5U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 5 is active: @( c)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 6U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 6 is active: @( d)\n");
    }
    if ((1U & (::IData)((triggers[0U] >> 7U)))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 7 is active: @( x65)\n");
    }
    if ((1U & (::IData)(triggers[1U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 64 is active: Internal 'ico' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vops___024root___ctor_var_reset(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___ctor_var_reset\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__VprimaryPorts.a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__VprimaryPorts.b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__VprimaryPorts.sa = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 12141819068343575154ull);
    vlSelf->__VprimaryPorts.sb = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 6713641428952057646ull);
    vlSelf->__VprimaryPorts.w = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 2482183445564601373ull);
    vlSelf->__VprimaryPorts.c = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 15598372446745583797ull);
    vlSelf->__VprimaryPorts.d = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 1720370409040345145ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__VprimaryPorts.x65, __VscopeHash, 5565949250761147633ull);
    vlSelf->__VprimaryPorts.y0 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 6954984905949551751ull);
    vlSelf->__VprimaryPorts.y1 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 4698530864673795457ull);
    vlSelf->__VprimaryPorts.y2 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 5735368184179705075ull);
    vlSelf->__VprimaryPorts.y3 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 2157179890692761452ull);
    vlSelf->__VprimaryPorts.y4 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 7064989601339700406ull);
    vlSelf->__VprimaryPorts.y5 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 8625064187836389528ull);
    vlSelf->__VprimaryPorts.y6 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 8404944756228925599ull);
    vlSelf->__VprimaryPorts.y7 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 782111197586084231ull);
    vlSelf->__VprimaryPorts.y8 = VL_SCOPED_RAND_RESET_I(16, __VscopeHash, 11124929766855875143ull);
    vlSelf->__VprimaryPorts.o0 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 4709259436872190324ull);
    vlSelf->__VprimaryPorts.o1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16871796271195187576ull);
    vlSelf->__VprimaryPorts.o2 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 6221000330064061286ull);
    vlSelf->__VprimaryPorts.o3 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 17472377812510545679ull);
    vlSelf->__VprimaryPorts.o4 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12832999154864337794ull);
    vlSelf->__VprimaryPorts.o5 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 14792693126327418652ull);
    vlSelf->__VprimaryPorts.o6 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 7145828664774455841ull);
    vlSelf->__VprimaryPorts.o7 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12038916434808490615ull);
    vlSelf->__VprimaryPorts.o8 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 18103318403592773315ull);
    vlSelf->__VprimaryPorts.o9 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 2156680626102001279ull);
    vlSelf->__VprimaryPorts.ys0 = VL_SCOPED_RAND_RESET_I(16, __VscopeHash, 4494510016399901666ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__VprimaryPorts.y65, __VscopeHash, 6152799911246850896ull);
    vlSelf->__VstlTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VstlTriggered.data(), sizeof(vlSelf->__VstlTriggered[0]), 1);
    vlSelf->__VicoTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VicoTriggered.data(), sizeof(vlSelf->__VicoTriggered[0]), 2);
    vlSelf->__Vtrigprevexpr___TOP__a__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__sa__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__sb__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__w__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__c__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__d__0 = 0;
    VL_ZERO_RESET_W(65, vlSelf->__Vtrigprevexpr___TOP__x65__0);
    vlSelf->__VicoDidInit = 0;
}
