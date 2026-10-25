// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

void Vbitop_t___ico_comb__TOP__t__0(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__0\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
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
    vlSelfRef.__PVT__o2 = vlSymsp->vlInst.TOP.__VprimaryPorts.o2;
    vlSelfRef.__PVT__o3 = vlSymsp->vlInst.TOP.__VprimaryPorts.o3;
}

void Vbitop_t___ico_comb__TOP__t__1(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__1\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__b = vlSymsp->vlInst.TOP.__VprimaryPorts.b;
}

void Vbitop_t___ico_comb__TOP__t__2(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__2\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__c = vlSymsp->vlInst.TOP.__VprimaryPorts.c;
}

void Vbitop_t___ico_comb__TOP__t__3(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__3\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__w = vlSymsp->vlInst.TOP.__VprimaryPorts.w;
}

void Vbitop_t___ico_comb__TOP__t__4(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__4\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__p = vlSymsp->vlInst.TOP.__VprimaryPorts.p;
}

void Vbitop_t___ico_comb__TOP__t__5(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__5\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__q = vlSymsp->vlInst.TOP.__VprimaryPorts.q;
}

void Vbitop_t___ico_comb__TOP__t__6(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__6\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__r = vlSymsp->vlInst.TOP.__VprimaryPorts.r;
}

void Vbitop_t___ico_comb__TOP__t__7(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__7\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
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
    vlSelfRef.__PVT__o4 = vlSymsp->vlInst.TOP.__VprimaryPorts.o4;
    vlSelfRef.__PVT__o5 = vlSymsp->vlInst.TOP.__VprimaryPorts.o5;
}

void Vbitop_t___ico_comb__TOP__t__8(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__8\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSymsp->vlInst.TOP.__VprimaryPorts.o1 = (1U & 
                                              ((VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 0U)) 
                                               | (VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U) 
                                                  & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.c), 0U))));
    vlSelfRef.__PVT__o1 = vlSymsp->vlInst.TOP.__VprimaryPorts.o1;
}

void Vbitop_t___ico_comb__TOP__t__9(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__9\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSymsp->vlInst.TOP.__VprimaryPorts.o6 = (1U & 
                                              ((VL_REDXOR_32(
                                                             (0x0fU 
                                                              & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a))) 
                                                ^ VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b), 7U)) 
                                               ^ (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.p)));
    vlSelfRef.__PVT__o6 = vlSymsp->vlInst.TOP.__VprimaryPorts.o6;
}

void Vbitop_t___ico_comb__TOP__t__10(Vbitop_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vbitop_t___ico_comb__TOP__t__10\n"); );
    Vbitop__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSymsp->vlInst.TOP.__VprimaryPorts.o7 = ((((VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 0U) 
                                                 & VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 1U)) 
                                                & VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 0x3fU)) 
                                               & (~ 
                                                  VL_BITSEL_IQII(64, vlSymsp->vlInst.TOP.__VprimaryPorts.w, 2U))) 
                                              & ((((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.p) 
                                                   & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.q)) 
                                                  & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.r)) 
                                                 & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.p)));
    vlSelfRef.__PVT__o7 = vlSymsp->vlInst.TOP.__VprimaryPorts.o7;
}
