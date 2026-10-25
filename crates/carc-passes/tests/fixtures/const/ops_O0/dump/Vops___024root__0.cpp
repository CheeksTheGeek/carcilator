// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

void Vops___024root___eval_sample(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_sample\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vops___024root___eval_triggers_vec__ico(Vops___024root* vlSelf);
#ifdef VL_DEBUG
VL_ATTR_COLD void Vops___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vops___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);
void Vops___024root___eval_body__ico(Vops___024root* vlSelf);

bool Vops___024root___eval_ico(Vops___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_ico\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGNBIT_QI(0U, vlSelfRef.__VicoTriggered[1U], firstIteration);
    Vops___024root___eval_triggers_vec__ico(vlSelf);
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vops___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    vlSelfRef.__VicoExecute = Vops___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (vlSelfRef.__VicoExecute) {
        Vops___024root___eval_body__ico(vlSelf);
    }
    return (vlSelfRef.__VicoExecute);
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

void Vops___024root___eval_triggers_vec__ico(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_triggers_vec__ico\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VicoTriggered[0U] = VL_EXTEND_QI(64,8, 
                                                 VL_CONCAT_III(8,4,4, 
                                                               VL_CONCAT_III(4,2,2, 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                VL_NEQ_W(3, vlSelfRef.__VprimaryPorts.x65, vlSelfRef.__Vtrigprevexpr___TOP__x65__0), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.d) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__d__0))), 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.c) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__c__0)), 
                                                                                (vlSelfRef.__VprimaryPorts.w 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__w__0))), 
                                                               VL_CONCAT_III(4,2,2, 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.sb) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__sb__0)), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.sa) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__sa__0))), 
                                                                             VL_CONCAT_III(2,1,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.b) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b__0)), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0))))));
    vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
    vlSelfRef.__Vtrigprevexpr___TOP__b__0 = vlSelfRef.__VprimaryPorts.b;
    vlSelfRef.__Vtrigprevexpr___TOP__sa__0 = vlSelfRef.__VprimaryPorts.sa;
    vlSelfRef.__Vtrigprevexpr___TOP__sb__0 = vlSelfRef.__VprimaryPorts.sb;
    vlSelfRef.__Vtrigprevexpr___TOP__w__0 = vlSelfRef.__VprimaryPorts.w;
    vlSelfRef.__Vtrigprevexpr___TOP__c__0 = vlSelfRef.__VprimaryPorts.c;
    vlSelfRef.__Vtrigprevexpr___TOP__d__0 = vlSelfRef.__VprimaryPorts.d;
    VL_ASSIGN_W(65, vlSelfRef.__Vtrigprevexpr___TOP__x65__0, vlSelfRef.__VprimaryPorts.x65);
    if (VL_UNLIKELY(((1U & (~ (::IData)(vlSelfRef.__VicoDidInit)))))) {
        vlSelfRef.__VicoDidInit = 1U;
        VL_ASSIGNBIT_QO(0U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(1U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(2U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(3U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(4U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(5U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(6U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(7U, vlSelfRef.__VicoTriggered[0U]);
    }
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

void Vops_t___ico_comb__TOP__t__0(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__1(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__2(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__3(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__4(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__5(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__6(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__7(Vops_t* vlSelf);
void Vops_t___ico_comb__TOP__t__8(Vops_t* vlSelf);

void Vops___024root___eval_body__ico(Vops___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vops___024root___eval_body__ico\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
    if ((((2ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__1((&vlSymsp->vlInst.TOP__t));
    }
    if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__2((&vlSymsp->vlInst.TOP__t));
    }
    if ((((8ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__3((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000010ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__4((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000020ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__5((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000040ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__6((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000080ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__7((&vlSymsp->vlInst.TOP__t));
    }
    if ((((3ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vops_t___ico_comb__TOP__t__8((&vlSymsp->vlInst.TOP__t));
    }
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
