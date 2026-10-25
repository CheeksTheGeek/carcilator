// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

VL_ATTR_COLD void Vbitop_t___stl_comb__TOP__t__0(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___stl_comb__TOP__t__0\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSelfRef.__PVT__b = vlSymsp->vlInst.TOP.__VprimaryPorts.b;
    vlSelfRef.__PVT__c = vlSymsp->vlInst.TOP.__VprimaryPorts.c;
    vlSelfRef.__PVT__w = vlSymsp->vlInst.TOP.__VprimaryPorts.w;
    vlSelfRef.__PVT__p = vlSymsp->vlInst.TOP.__VprimaryPorts.p;
    vlSelfRef.__PVT__q = vlSymsp->vlInst.TOP.__VprimaryPorts.q;
    vlSelfRef.__PVT__r = vlSymsp->vlInst.TOP.__VprimaryPorts.r;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o2 = (1U & 
                                              (((VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                 & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 1U)) 
                                                & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 2U)) 
                                               & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 3U)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o3 = (1U & 
                                              ((VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                | VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 1U)) 
                                               | (~ 
                                                  VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U))));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o4 = (1U & 
                                              (((VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                 ^ 
                                                 VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 1U)) 
                                                ^ VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U)) 
                                               ^ VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 3U)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o5 = ((0x5aU 
                                               == (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a)) 
                                              & (VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 1U) 
                                                 & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 2U)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o1 = (1U & 
                                              ((VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 0U)) 
                                               | (VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                  & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.c), 0U))));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o6 = (1U & 
                                              ((VL_REDXOR_32(
                                                             (0x0fU 
                                                              & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a))) 
                                                ^ VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 7U)) 
                                               ^ (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.p)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o7 = ((((VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 0U) 
                                                 & VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 1U)) 
                                                & VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 0x3fU)) 
                                               & (~ 
                                                  VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 2U))) 
                                              & ((((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.p) 
                                                   & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.q)) 
                                                  & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.r)) 
                                                 & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.p)));
    vlSelfRef.__PVT__o2 = vlSymsp->vlInst.TOP.__VprimaryPorts.o2;
    vlSelfRef.__PVT__o3 = vlSymsp->vlInst.TOP.__VprimaryPorts.o3;
    vlSelfRef.__PVT__o4 = vlSymsp->vlInst.TOP.__VprimaryPorts.o4;
    vlSelfRef.__PVT__o5 = vlSymsp->vlInst.TOP.__VprimaryPorts.o5;
    vlSelfRef.__PVT__o1 = vlSymsp->vlInst.TOP.__VprimaryPorts.o1;
    vlSelfRef.__PVT__o6 = vlSymsp->vlInst.TOP.__VprimaryPorts.o6;
    vlSelfRef.__PVT__o7 = vlSymsp->vlInst.TOP.__VprimaryPorts.o7;
}

VL_ATTR_COLD void Vbitop_t___ctor_var_reset(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ctor_var_reset\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__PVT__a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__PVT__b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__PVT__c = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 15598372446745583797ull);
    vlSelf->__PVT__w = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 2482183445564601373ull);
    vlSelf->__PVT__p = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 14074675935524643836ull);
    vlSelf->__PVT__q = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 8861071527689086543ull);
    vlSelf->__PVT__r = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16978132545290669629ull);
    vlSelf->__PVT__o1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16871796271195187576ull);
    vlSelf->__PVT__o2 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 6221000330064061286ull);
    vlSelf->__PVT__o3 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 17472377812510545679ull);
    vlSelf->__PVT__o4 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12832999154864337794ull);
    vlSelf->__PVT__o5 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 14792693126327418652ull);
    vlSelf->__PVT__o6 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 7145828664774455841ull);
    vlSelf->__PVT__o7 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12038916434808490615ull);
}
