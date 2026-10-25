// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vparams.h for the primary calling header

#include "Vparams__pch.h"

VL_ATTR_COLD void Vparams___024root___eval_static(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_static\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
}

VL_ATTR_COLD void Vparams___024root___eval_initial(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_initial\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    {
        // Inlined CFunc: _eval_initial__TOP
        vlSelfRef.__VprimaryPorts.z = 0U;
        vlSelfRef.__VprimaryPorts.x = 3U;
        vlSelfRef.__VprimaryPorts.o = 1U;
    }
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vparams___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
VL_ATTR_COLD bool Vparams___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in);

VL_ATTR_COLD bool Vparams___024root___eval_stl(Vparams___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_stl\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VstlExecute;
    // Body
    vlSelfRef.__VstlTriggered[0U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VstlTriggered[0U]) 
                                     | (::IData)((::IData)(firstIteration)));
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vparams___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
    }
#endif
    __VstlExecute = Vparams___024root___trigger_anySet__stl(vlSelfRef.__VstlTriggered);
    if (__VstlExecute) {
        {
            // Inlined CFunc: _eval_body__stl
            if ((((1ULL & vlSelfRef.__VstlTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y = vlSelfRef.__VprimaryPorts.a;
                }
            }
        }
    }
    return (__VstlExecute);
}

VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__stl(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_dump_triggers__stl\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vparams___024root___dump_triggers__stl(vlSelfRef.__VstlTriggered, "stl"s);
#endif
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vparams___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG

VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__ico(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_dump_triggers__ico\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
#ifdef VL_DEBUG
    Vparams___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
#endif
}

VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__act(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_dump_triggers__act\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__nba(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_dump_triggers__nba\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__obs(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_dump_triggers__obs\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vparams___024root___eval_dump_triggers__react(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_dump_triggers__react\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vparams___024root___eval_final(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_final\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vparams___024root___dump_triggers__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___dump_triggers__stl\n"); );
    // Body
    if ((1U & (~ (::IData)(Vparams___024root___trigger_anySet__stl(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: Internal 'stl' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD bool Vparams___024root___trigger_anySet__stl(const ::VlUnpacked<::QData/*63:0*/, 1> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___trigger_anySet__stl\n"); );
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

bool Vparams___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

#ifdef VL_DEBUG
VL_ATTR_COLD void Vparams___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___dump_triggers__ico\n"); );
    // Body
    if ((1U & (~ (::IData)(Vparams___024root___trigger_anySet__ico(triggers))))) {
        VL_DBG_MSGS("         No '" + tag + "' region triggers active\n");
    }
    if ((1U & (::IData)(triggers[0U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 0 is active: @( a)\n");
    }
    if ((1U & (::IData)(triggers[1U]))) {
        VL_DBG_MSGS("         '" + tag + "' region trigger index 64 is active: Internal 'ico' trigger - first iteration\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vparams___024root___ctor_var_reset(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___ctor_var_reset\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__VprimaryPorts.a = VL_SCOPED_RAND_RESET_I(4, __VscopeHash, 510903276987443985ull);
    vlSelf->__VprimaryPorts.y = VL_SCOPED_RAND_RESET_I(4, __VscopeHash, 11123243248953317070ull);
    vlSelf->__VprimaryPorts.x = VL_SCOPED_RAND_RESET_I(4, __VscopeHash, 9409450202036847209ull);
    vlSelf->__VprimaryPorts.z = VL_SCOPED_RAND_RESET_I(4, __VscopeHash, 9847161165854524911ull);
    vlSelf->__VprimaryPorts.o = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 13210364986222294696ull);
    vlSelf->__VstlTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VstlTriggered.data(), sizeof(vlSelf->__VstlTriggered[0]), 1);
    vlSelf->__VicoTriggered[0] = 0;
    VL_UNPACKED_FILL(vlSelf->__VicoTriggered.data(), sizeof(vlSelf->__VicoTriggered[0]), 2);
    vlSelf->__Vtrigprevexpr___TOP__a__0 = 0;
    vlSelf->__VicoDidInit = 0;
}
