// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

VL_ATTR_COLD void Vctrl___024root___eval_static(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_static\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__Vtrigprevexpr___TOP__clk__0 = vlSelfRef.__VprimaryPorts.clk;
    vlSelfRef.__Vtrigprevexpr___TOP__sel__0 = vlSelfRef.__VprimaryPorts.sel;
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    vlSelfRef.__Vtrigprevexpr___TOP__clk__1 = vlSelfRef.__VprimaryPorts.clk;
}

VL_ATTR_COLD void Vctrl___024root___eval_initial(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_initial\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
VL_ATTR_COLD bool Vctrl___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in);
VL_ATTR_COLD void Vctrl___024root___eval_body__stl(Vctrl___024root* vlSelf);

VL_ATTR_COLD bool Vctrl___024root___eval_stl(Vctrl___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_stl\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGNBIT_QI(0U, vlSelfRef.__VstlTriggered[0U], firstIteration);
    vlSelfRef.__VstlFirstIteration = firstIteration;
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vctrl___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
    }
#endif
    vlSelfRef.__VstlExecute = Vctrl___024root___trigger_anySet__stl(vlSelfRef.__VstlTriggered);
    if (vlSelfRef.__VstlExecute) {
        Vctrl___024root___eval_body__stl(vlSelf);
    }
    return (vlSelfRef.__VstlExecute);
}

VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__stl(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_dump_triggers__stl\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vctrl___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__ico(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_dump_triggers__ico\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vctrl___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__act(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__act(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_dump_triggers__act\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vctrl___024root___dump_triggers__act(vlSelfRef.__VactTriggered, "act"s);
#endif
}

VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__nba(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_dump_triggers__nba\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vctrl___024root___dump_triggers__act(vlSelfRef.__VnbaTriggered, "nba"s);
#endif
}

VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__obs(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_dump_triggers__obs\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vctrl___024root___eval_dump_triggers__react(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_dump_triggers__react\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vctrl___024root___eval_final(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_final\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vctrl___024root___eval_triggers_vec__stl(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_triggers_vec__stl\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___dump_triggers__stl\n"); );
    // Body
    if ((1U & (~ (::IData)(Vctrl___024root___trigger_anySet__stl(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: Internal 'stl' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD bool Vctrl___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___trigger_anySet__stl\n"); );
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

VL_ATTR_COLD void Vctrl_t___stl_comb__TOP__t__0(Vctrl_t* vlSelf);

VL_ATTR_COLD void Vctrl___024root___eval_body__stl(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___eval_body__stl\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((1ULL & vlSelfRef.__VstlTriggered[0U])) != 0ULL)) {
        Vctrl_t___stl_comb__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
}

bool Vctrl___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___dump_triggers__ico\n"); );
    // Body
    if ((1U & (~ (::IData)(Vctrl___024root___trigger_anySet__ico(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @( clk)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 1U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 1 is active: @( sel)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 2U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 2 is active: @( a)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 3U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 3 is active: @( b)\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[1U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 64 is active: Internal 'ico' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

bool Vctrl___024root___trigger_anySet__act(const ::VlUnpacked<::QData/*63:0*/, 1> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vctrl___024root___dump_triggers__act(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___dump_triggers__act\n"); );
    // Body
    if ((1U & (~ (::IData)(Vctrl___024root___trigger_anySet__act(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & VL_BITSEL_IQII(64, triggers[0U], 0U))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @(posedge clk)\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vctrl___024root___ctor_var_reset(Vctrl___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vctrl___024root___ctor_var_reset\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__VprimaryPorts.clk = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16707436170211756652ull);
    vlSelf->__VprimaryPorts.sel = VL_SCOPED_RAND_RESET_I(2, __VscopeHash, 14660815779230110548ull);
    vlSelf->__VprimaryPorts.a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__VprimaryPorts.b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__VprimaryPorts.y = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 11123243248953317070ull);
    vlSelf->__VprimaryPorts.z = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 9847161165854524911ull);
    vlSelf->__VprimaryPorts.w = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 2482183445564601373ull);
    vlSelf->__VstlTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VstlTriggered.data(), sizeof(vlSelf->__VstlTriggered[0]), 1);
    vlSelf->__VicoTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VicoTriggered.data(), sizeof(vlSelf->__VicoTriggered[0]), 2);
    vlSelf->__Vtrigprevexpr___TOP__clk__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__sel__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__a__0 = 0;
    vlSelf->__Vtrigprevexpr___TOP__b__0 = 0;
    vlSelf->__VicoDidInit = 0;
    vlSelf->__VactTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VactTriggered.data(), sizeof(vlSelf->__VactTriggered[0]), 1);
    vlSelf->__Vtrigprevexpr___TOP__clk__1 = 0;
    vlSelf->__VnbaTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VnbaTriggered.data(), sizeof(vlSelf->__VnbaTriggered[0]), 1);
}
