// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

void Vwidth___024root___eval_sample(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_sample\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vwidth___024root___eval_triggers_vec__ico(Vwidth___024root* vlSelf);
#ifdef VL_DEBUG
VL_ATTR_COLD void Vwidth___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vwidth___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);
void Vwidth___024root___eval_body__ico(Vwidth___024root* vlSelf);

bool Vwidth___024root___eval_ico(Vwidth___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_ico\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGNBIT_QI(0U, vlSelfRef.__VicoTriggered[1U], firstIteration);
    Vwidth___024root___eval_triggers_vec__ico(vlSelf);
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vwidth___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    vlSelfRef.__VicoExecute = Vwidth___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (vlSelfRef.__VicoExecute) {
        Vwidth___024root___eval_body__ico(vlSelf);
    }
    return (vlSelfRef.__VicoExecute);
}

bool Vwidth___024root___eval_act(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_act\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_inact(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_inact\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_nba(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_nba\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_obs(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_obs\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vwidth___024root___eval_react(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_react\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vwidth___024root___eval_postponed(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_postponed\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vwidth___024root___eval_triggers_vec__ico(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_triggers_vec__ico\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VicoTriggered[0U] = VL_EXTEND_QI(64,16, 
                                                 VL_CONCAT_III(16,8,8, 
                                                               VL_EXTEND_II(8,4, 
                                                                            VL_CONCAT_III(4,2,2, 
                                                                                VL_CONCAT_III(2,1,1, 
                                                                                (vlSelfRef.__VprimaryPorts.s64 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__s64__0), 
                                                                                (vlSelfRef.__VprimaryPorts.s32 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__s32__0)), 
                                                                                VL_CONCAT_III(2,1,1, 
                                                                                VL_NEQ_W(4, vlSelfRef.__VprimaryPorts.b128, vlSelfRef.__Vtrigprevexpr___TOP__b128__0), 
                                                                                VL_NEQ_W(4, vlSelfRef.__VprimaryPorts.a128, vlSelfRef.__Vtrigprevexpr___TOP__a128__0)))), 
                                                               VL_CONCAT_III(8,4,4, 
                                                                             VL_CONCAT_III(4,2,2, 
                                                                                VL_CONCAT_III(2,1,1, 
                                                                                VL_NEQ_W(3, vlSelfRef.__VprimaryPorts.a65, vlSelfRef.__Vtrigprevexpr___TOP__a65__0), 
                                                                                (vlSelfRef.__VprimaryPorts.b64 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__b64__0)), 
                                                                                VL_CONCAT_III(2,1,1, 
                                                                                (vlSelfRef.__VprimaryPorts.a64 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__a64__0), 
                                                                                (vlSelfRef.__VprimaryPorts.a33 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__a33__0))), 
                                                                             VL_CONCAT_III(4,2,2, 
                                                                                VL_CONCAT_III(2,1,1, 
                                                                                (vlSelfRef.__VprimaryPorts.b32 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__b32__0), 
                                                                                (vlSelfRef.__VprimaryPorts.a32 
                                                                                != vlSelfRef.__Vtrigprevexpr___TOP__a32__0)), 
                                                                                VL_CONCAT_III(2,1,1, 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.b1) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__b1__0)), 
                                                                                ((::IData)(vlSelfRef.__VprimaryPorts.a1) 
                                                                                != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a1__0)))))));
    vlSelfRef.__Vtrigprevexpr___TOP__a1__0 = vlSelfRef.__VprimaryPorts.a1;
    vlSelfRef.__Vtrigprevexpr___TOP__b1__0 = vlSelfRef.__VprimaryPorts.b1;
    vlSelfRef.__Vtrigprevexpr___TOP__a32__0 = vlSelfRef.__VprimaryPorts.a32;
    vlSelfRef.__Vtrigprevexpr___TOP__b32__0 = vlSelfRef.__VprimaryPorts.b32;
    vlSelfRef.__Vtrigprevexpr___TOP__a33__0 = vlSelfRef.__VprimaryPorts.a33;
    vlSelfRef.__Vtrigprevexpr___TOP__a64__0 = vlSelfRef.__VprimaryPorts.a64;
    vlSelfRef.__Vtrigprevexpr___TOP__b64__0 = vlSelfRef.__VprimaryPorts.b64;
    VL_ASSIGN_W(65, vlSelfRef.__Vtrigprevexpr___TOP__a65__0, vlSelfRef.__VprimaryPorts.a65);
    VL_ASSIGN_W(128, vlSelfRef.__Vtrigprevexpr___TOP__a128__0, vlSelfRef.__VprimaryPorts.a128);
    VL_ASSIGN_W(128, vlSelfRef.__Vtrigprevexpr___TOP__b128__0, vlSelfRef.__VprimaryPorts.b128);
    vlSelfRef.__Vtrigprevexpr___TOP__s32__0 = vlSelfRef.__VprimaryPorts.s32;
    vlSelfRef.__Vtrigprevexpr___TOP__s64__0 = vlSelfRef.__VprimaryPorts.s64;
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
        VL_ASSIGNBIT_QO(8U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(9U, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(0x0000000aU, vlSelfRef.__VicoTriggered[0U]);
        VL_ASSIGNBIT_QO(0x0000000bU, vlSelfRef.__VicoTriggered[0U]);
    }
}

bool Vwidth___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___trigger_anySet__ico\n"); );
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

void Vwidth_t___ico_comb__TOP__t__0(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__1(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__2(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__3(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__4(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__5(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__6(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__7(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__8(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__9(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__10(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__11(Vwidth_t* vlSelf);
void Vwidth_t___ico_comb__TOP__t__12(Vwidth_t* vlSelf);

void Vwidth___024root___eval_body__ico(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_body__ico\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__0((&vlSymsp->vlInst.TOP__t));
    }
    if ((((2ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__1((&vlSymsp->vlInst.TOP__t));
    }
    if ((((4ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__2((&vlSymsp->vlInst.TOP__t));
    }
    if ((((8ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__3((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000010ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__4((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000020ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__5((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000040ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__6((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000080ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__7((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000100ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__8((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000200ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__9((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000400ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__10((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x0000000000000800ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__11((&vlSymsp->vlInst.TOP__t));
    }
    if ((((0x000000000000000cULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
        Vwidth_t___ico_comb__TOP__t__12((&vlSymsp->vlInst.TOP__t));
    }
}

#ifdef VL_DEBUG
void Vwidth___024root___eval_debug_assertions(Vwidth___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwidth___024root___eval_debug_assertions\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a1 
                      & 0xfeU)))) {
        Verilated::overWidthError("a1");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.b1 
                      & 0xfeU)))) {
        Verilated::overWidthError("b1");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a33 
                      & 0ULL)))) {
        Verilated::overWidthError("a33");
    }
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a65[2U] 
                      & 0xfffffffeU)))) {
        Verilated::overWidthError("a65");
    }
}
#endif  // VL_DEBUG
