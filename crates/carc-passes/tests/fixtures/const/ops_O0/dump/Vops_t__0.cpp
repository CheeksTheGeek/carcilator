// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

void Vops_t___ico_comb__TOP__t__0(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__0\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y0 = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y2 = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y3 = (0x000000ffU 
                                              & (- 
                                                 (- (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a))));
    vlSymsp->vlInst.TOP.__VprimaryPorts.y5 = (0x1fU 
                                              & (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a));
    vlSymsp->vlInst.TOP.__VprimaryPorts.y6 = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y7 = (0x000000ffU 
                                              & ((::IData)(1U) 
                                                 + 
                                                 ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a) 
                                                  << 3U)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.y8 = (VL_EXTEND_II(16,8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a)) 
                                              | VL_CONCAT_III(16,8,8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a), 0U));
    vlSelfRef.__PVT__y0 = vlSymsp->vlInst.TOP.__VprimaryPorts.y0;
    vlSelfRef.__PVT__y2 = vlSymsp->vlInst.TOP.__VprimaryPorts.y2;
    vlSelfRef.__PVT__y3 = vlSymsp->vlInst.TOP.__VprimaryPorts.y3;
    vlSelfRef.__PVT__y5 = vlSymsp->vlInst.TOP.__VprimaryPorts.y5;
    vlSelfRef.__PVT__y6 = vlSymsp->vlInst.TOP.__VprimaryPorts.y6;
    vlSelfRef.__PVT__y7 = vlSymsp->vlInst.TOP.__VprimaryPorts.y7;
    vlSelfRef.__PVT__y8 = vlSymsp->vlInst.TOP.__VprimaryPorts.y8;
}

void Vops_t___ico_comb__TOP__t__1(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__1\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__b = vlSymsp->vlInst.TOP.__VprimaryPorts.b;
}

void Vops_t___ico_comb__TOP__t__2(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__2\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__sa = vlSymsp->vlInst.TOP.__VprimaryPorts.sa;
    vlSymsp->vlInst.TOP.__VprimaryPorts.ys0 = VL_CONCAT_III(16,8,8, 
                                                            (0x000000ffU 
                                                             & VL_REPLICATE_IOI(1, 
                                                                                (1U 
                                                                                & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sa), 7U)), 8U)), (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sa));
    vlSelfRef.__PVT__ys0 = vlSymsp->vlInst.TOP.__VprimaryPorts.ys0;
}

void Vops_t___ico_comb__TOP__t__3(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__3\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__sb = vlSymsp->vlInst.TOP.__VprimaryPorts.sb;
}

void Vops_t___ico_comb__TOP__t__4(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__4\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__w = vlSymsp->vlInst.TOP.__VprimaryPorts.w;
}

void Vops_t___ico_comb__TOP__t__5(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__5\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__c = vlSymsp->vlInst.TOP.__VprimaryPorts.c;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o8 = vlSymsp->vlInst.TOP.__VprimaryPorts.c;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o9 = ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.c) 
                                              & (~ (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.c)));
    vlSelfRef.__PVT__o8 = vlSymsp->vlInst.TOP.__VprimaryPorts.o8;
    vlSelfRef.__PVT__o9 = vlSymsp->vlInst.TOP.__VprimaryPorts.o9;
}

void Vops_t___ico_comb__TOP__t__6(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__6\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__d = vlSymsp->vlInst.TOP.__VprimaryPorts.d;
}

void Vops_t___ico_comb__TOP__t__7(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__7\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::VlWide<3>/*95:0*/ __Vtemp_1;
    ::VlWide<3>/*95:0*/ __Vtemp_2;
    ::VlWide<3>/*95:0*/ __Vtemp_3;
    // Body
    VL_ASSIGN_W(65, vlSelfRef.__PVT__x65, vlSymsp->vlInst.TOP.__VprimaryPorts.x65);
    VL_CONST_W_3X(96,__Vtemp_1,0x00000001,0xffffffff,0xffffffff);
    VL_CONST_W_3X(65,__Vtemp_2,0x00000001,0x00000000,0x00000000);
    VL_ADD_W(3, __Vtemp_3, __Vtemp_2, vlSymsp->vlInst.TOP.__VprimaryPorts.x65);
    VL_AND_W(3, vlSymsp->vlInst.TOP.__VprimaryPorts.y65, __Vtemp_1, __Vtemp_3);
    VL_ASSIGN_W(65, vlSelfRef.__PVT__y65, vlSymsp->vlInst.TOP.__VprimaryPorts.y65);
}

void Vops_t___ico_comb__TOP__t__8(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ico_comb__TOP__t__8\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSymsp->vlInst.TOP.__VprimaryPorts.o6 = ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a) 
                                              == (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o7 = ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a) 
                                              == (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b));
    vlSelfRef.__PVT__o6 = vlSymsp->vlInst.TOP.__VprimaryPorts.o6;
    vlSelfRef.__PVT__o7 = vlSymsp->vlInst.TOP.__VprimaryPorts.o7;
}
