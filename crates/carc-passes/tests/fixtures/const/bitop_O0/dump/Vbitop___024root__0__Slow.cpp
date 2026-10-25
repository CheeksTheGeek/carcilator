// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

VL_ATTR_COLD void Vbitop___024root___eval_static(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_static\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    vlSelfRef.__Vtrigprevexpr___TOP__c__0 = vlSelfRef.__VprimaryPorts.c;
    vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
    vlSelfRef.__Vtrigprevexpr___TOP__p__0 = vlSelfRef.__VprimaryPorts.p;
    vlSelfRef.__Vtrigprevexpr___TOP__q__0 = vlSelfRef.__VprimaryPorts.q;
    vlSelfRef.__Vtrigprevexpr___TOP__r__0 = vlSelfRef.__VprimaryPorts.r;
}

VL_ATTR_COLD void Vbitop___024root___eval_initial(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_initial\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
VL_ATTR_COLD bool Vbitop___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in);
VL_ATTR_COLD void Vbitop___024root___eval_body__stl(Vbitop___024root* vlSelf);

VL_ATTR_COLD bool Vbitop___024root___eval_stl(Vbitop___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_stl\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGNBIT_QI(0U, vlSelfRef.__VstlTriggered[0U], firstIteration);
    vlSelfRef.__VstlFirstIteration = firstIteration;
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vbitop___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
    }
#endif
    vlSelfRef.__VstlExecute = Vbitop___024root___trigger_anySet__stl(vlSelfRef.__VstlTriggered);
    if (vlSelfRef.__VstlExecute) {
        Vbitop___024root___eval_body__stl(vlSelf);
    }
    return (vlSelfRef.__VstlExecute);
}

VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__stl(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_dump_triggers__stl\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vbitop___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__ico(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_dump_triggers__ico\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vbitop___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
#endif
}

VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__act(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_dump_triggers__act\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__nba(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_dump_triggers__nba\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__obs(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_dump_triggers__obs\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vbitop___024root___eval_dump_triggers__react(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_dump_triggers__react\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vbitop___024root___eval_final(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_final\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vbitop___024root___eval_triggers_vec__stl(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_triggers_vec__stl\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___dump_triggers__stl\n"); );
    // Body
    if ((1U & (~ (::IData)(Vbitop___024root___trigger_anySet__stl(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: Internal 'stl' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD bool Vbitop___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___trigger_anySet__stl\n"); );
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

VL_ATTR_COLD void Vbitop_t___stl_comb__TOP__t__0(Vbitop_t* vlSelf);

VL_ATTR_COLD void Vbitop___024root___eval_body__stl(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_body__stl\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((1ULL & vlSelfRef.__VstlTriggered[0U])) != 0ULL)) {
        Vbitop_t___stl_comb__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
}

bool Vbitop___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___dump_triggers__ico\n"); );
    // Body
    if ((1U & (~ (::IData)(Vbitop___024root___trigger_anySet__ico(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @( a)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 1U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 1 is active: @( b)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 2U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 2 is active: @( c)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 3U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 3 is active: @( w)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 4U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 4 is active: @( p)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 5U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 5 is active: @( q)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 6U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 6 is active: @( r)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[1U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 64 is active: Internal 'ico' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vbitop___024root___ctor_var_reset(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___ctor_var_reset\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__VprimaryPorts.a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__VprimaryPorts.b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__VprimaryPorts.c = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 15598372446745583797ull);
    vlSelf->__VprimaryPorts.w = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 2482183445564601373ull);
    vlSelf->__VprimaryPorts.p = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 14074675935524643836ull);
    vlSelf->__VprimaryPorts.q = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 8861071527689086543ull);
    vlSelf->__VprimaryPorts.r = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16978132545290669629ull);
    vlSelf->__VprimaryPorts.o1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16871796271195187576ull);
    vlSelf->__VprimaryPorts.o2 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 6221000330064061286ull);
    vlSelf->__VprimaryPorts.o3 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 17472377812510545679ull);
    vlSelf->__VprimaryPorts.o4 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12832999154864337794ull);
    vlSelf->__VprimaryPorts.o5 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 14792693126327418652ull);
    vlSelf->__VprimaryPorts.o6 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 7145828664774455841ull);
    vlSelf->__VprimaryPorts.o7 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12038916434808490615ull);
    vlSelf->__VstlTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VstlTriggered.data(), sizeof(vlSelf->__VstlTriggered[0]), 1);
    vlSelf->__VicoTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VicoTriggered.data(), sizeof(vlSelf->__VicoTriggered[0]), 2);
    vlSelf->__Vtrigprevexpr___TOP__a__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__c__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__w__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__p__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__q__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__r__0 = 0;
    vlSelf->__VicoDidInit = 0;
}
