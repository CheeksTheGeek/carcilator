// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

void Vbitop___024root___eval_sample(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_sample\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vbitop___024root___eval_triggers_vec__ico(Vbitop___024root* vlSelf);
#ifdef VL_DEBUG
VL_ATTR_COLD void Vbitop___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vbitop___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);
void Vbitop___024root___eval_body__ico(Vbitop___024root* vlSelf);

bool Vbitop___024root___eval_ico(Vbitop___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_ico\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGNBIT_QI(0U, vlSelfRef.__VicoTriggered[1U], firstIteration);
    Vbitop___024root___eval_triggers_vec__ico(vlSelf);
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vbitop___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    vlSelfRef.__VicoExecute = Vbitop___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (vlSelfRef.__VicoExecute) {
        Vbitop___024root___eval_body__ico(vlSelf);
    }
    return (vlSelfRef.__VicoExecute);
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

void Vbitop___024root___eval_triggers_vec__ico(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_triggers_vec__ico\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VicoTriggered[0U] = VL_EXTEND_QI(64,8, 
                                                 VL_CONCAT_III(8,4,4, 
                                                               VL_CONCAT_III(4,2,2, 
                                                                             VL_EXTEND_II(2,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.r) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__r__0))), 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.q) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__q__0)), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.p) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__p__0)))), 
                                                               VL_CONCAT_III(4,2,2, 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                (vlSelfRef.__VprimaryPorts.w 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__w__0), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.c) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__c__0))), 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0))))));
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    vlSelfRef.__Vtrigprevexpr___TOP__c__0 = vlSelfRef.__VprimaryPorts.c;
    vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
    vlSelfRef.__Vtrigprevexpr___TOP__p__0 = vlSelfRef.__VprimaryPorts.p;
    vlSelfRef.__Vtrigprevexpr___TOP__q__0 = vlSelfRef.__VprimaryPorts.q;
    vlSelfRef.__Vtrigprevexpr___TOP__r__0 = vlSelfRef.__VprimaryPorts.r;
    if (VL_UNLIKELY(((1U & (~ (::IData)(vlSelfRef.__VicoDidInit)))))) {
        vlSelfRef.__VicoDidInit = 1U;
        VL_ASSIGNBIT_QO(0U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(1U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(2U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(3U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(4U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(5U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(6U, vlSelfRef.__VicoTriggered[0U]);
    }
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

void Vbitop_t___ico_comb__TOP__t__0(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__1(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__2(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__3(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__4(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__5(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__6(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__7(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__8(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__9(Vbitop_t* vlSelf);
void Vbitop_t___ico_comb__TOP__t__10(Vbitop_t* vlSelf);

void Vbitop___024root___eval_body__ico(Vbitop___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vbitop___024root___eval_body__ico\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
    if ((((2ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__1((&vlSymsp->vlInst.TOP__t));
    }
    if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__2((&vlSymsp->vlInst.TOP__t));
    }
    if ((((8ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__3((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000010ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__4((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000020ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__5((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000040ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__6((&vlSymsp->vlInst.TOP__t));
    }
    if ((((3ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__7((&vlSymsp->vlInst.TOP__t));
    }
    if ((((7ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__8((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000013ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__9((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000078ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vbitop_t___ico_comb__TOP__t__10((&vlSymsp->vlInst.TOP__t));
    }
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
