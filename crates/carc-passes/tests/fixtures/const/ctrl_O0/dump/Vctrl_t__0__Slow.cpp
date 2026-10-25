// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

VL_ATTR_COLD void Vctrl_t___stl_comb__TOP__t__0(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___stl_comb__TOP__t__0\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__c = (1U & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U));
    vlSelfRef.__PVT__d = (1U & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 0U));
    vlSelfRef.__PVT__e = (1U & VL_BITSEL_IIII(2, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sel), 0U));
    vlSelfRef.__PVT__f = (1U & (~ VL_BITSEL_IIII(2, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sel), 0U)));
    vlSelfRef.__PVT__g = (1U & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 1U));
    vlSelfRef.__PVT__clk = vlSymsp->vlInst.TOP.__VprimaryPorts.clk;
    vlSelfRef.__PVT__sel = vlSymsp->vlInst.TOP.__VprimaryPorts.sel;
    vlSelfRef.__PVT__a = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSelfRef.__PVT__b = vlSymsp->vlInst.TOP.__VprimaryPorts.b;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.z = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.w = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSelfRef.__PVT__y = vlSymsp->vlInst.TOP.__VprimaryPorts.y;
    vlSelfRef.__PVT__z = vlSymsp->vlInst.TOP.__VprimaryPorts.z;
    vlSelfRef.__PVT__w = vlSymsp->vlInst.TOP.__VprimaryPorts.w;
}

VL_ATTR_COLD void Vctrl_t___ctor_var_reset(Vctrl_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vctrl_t___ctor_var_reset\n"); );
    Vctrl__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__PVT__clk = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16707436170211756652ull);
    vlSelf->__PVT__sel = VL_SCOPED_RAND_RESET_I(2, __VscopeHash, 14660815779230110548ull);
    vlSelf->__PVT__a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__PVT__b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__PVT__y = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 11123243248953317070ull);
    vlSelf->__PVT__z = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 9847161165854524911ull);
    vlSelf->__PVT__w = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 2482183445564601373ull);
    vlSelf->__PVT__r = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16978132545290669629ull);
    vlSelf->__PVT__c = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 15598372446745583797ull);
    vlSelf->__PVT__d = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 1720370409040345145ull);
    vlSelf->__PVT__e = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 8148669997605808657ull);
    vlSelf->__PVT__f = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 6217145520856553898ull);
    vlSelf->__PVT__g = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 13110760720460257827ull);
    vlSelf->__Vdly__r_0 = 0;
}
