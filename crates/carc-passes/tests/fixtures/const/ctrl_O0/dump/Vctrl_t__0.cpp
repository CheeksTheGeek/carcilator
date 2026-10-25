// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

void Vctrl_t___ico_comb__TOP__t__0(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___ico_comb__TOP__t__0\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__c = (1U & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U));
    vlSelfRef.__PVT__g = (1U & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 1U));
    vlSelfRef.__PVT__a = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.z = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.w = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSelfRef.__PVT__y = vlSymsp->vlInst.TOP.__VprimaryPorts.y;
    vlSelfRef.__PVT__z = vlSymsp->vlInst.TOP.__VprimaryPorts.z;
    vlSelfRef.__PVT__w = vlSymsp->vlInst.TOP.__VprimaryPorts.w;
}

void Vctrl_t___ico_comb__TOP__t__1(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___ico_comb__TOP__t__1\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__d = (1U & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 0U));
    vlSelfRef.__PVT__b = vlSymsp->vlInst.TOP.__VprimaryPorts.b;
}

void Vctrl_t___ico_comb__TOP__t__2(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___ico_comb__TOP__t__2\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__e = (1U & VL_BITSEL_IIII(2, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sel), 0U));
    vlSelfRef.__PVT__f = (1U & (~ VL_BITSEL_IIII(2, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sel), 0U)));
    vlSelfRef.__PVT__sel = vlSymsp->vlInst.TOP.__VprimaryPorts.sel;
}

void Vctrl_t___ico_comb__TOP__t__3(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___ico_comb__TOP__t__3\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__clk = vlSymsp->vlInst.TOP.__VprimaryPorts.clk;
}

void Vctrl_t___nba_sequent__TOP__t__0(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___nba_sequent__TOP__t__0\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__Vdly__r_0 = vlSelfRef.__PVT__r;
    vlSelfRef.__Vdly__r_0 = ((1U == (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sel))
                              ? (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b)
                              : (::IData)(vlSelfRef.__PVT__r));
    vlSelfRef.__Vdly__r_0 = 2U;
    vlSelfRef.__PVT__r = vlSelfRef.__Vdly__r_0;
}
