// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

VL_ATTR_COLD void Vops_t___eval_initial__TOP__t(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___eval_initial__TOP__t\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSymsp->vlInst.TOP.__VprimaryPorts.y1 = 0U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y4 = 0U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o0 = 1U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o1 = 0U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o2 = 1U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o3 = 0U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o4 = 1U;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o5 = 0U;
}

VL_ATTR_COLD void Vops_t___stl_comb__TOP__t__0(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___stl_comb__TOP__t__0\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::VlWide<3>/*95:0*/ __Vtemp_1;
    ::VlWide<3>/*95:0*/ __Vtemp_2;
    ::VlWide<3>/*95:0*/ __Vtemp_3;
    // Body
    vlSelfRef.__PVT__a = vlSymsp->vlInst.TOP.__VprimaryPorts.a;
    vlSelfRef.__PVT__b = vlSymsp->vlInst.TOP.__VprimaryPorts.b;
    vlSelfRef.__PVT__sa = vlSymsp->vlInst.TOP.__VprimaryPorts.sa;
    vlSelfRef.__PVT__sb = vlSymsp->vlInst.TOP.__VprimaryPorts.sb;
    vlSelfRef.__PVT__w = vlSymsp->vlInst.TOP.__VprimaryPorts.w;
    vlSelfRef.__PVT__c = vlSymsp->vlInst.TOP.__VprimaryPorts.c;
    vlSelfRef.__PVT__d = vlSymsp->vlInst.TOP.__VprimaryPorts.d;
    VL_ASSIGN_W(65, vlSelfRef.__PVT__x65, vlSymsp->vlInst.TOP.__VprimaryPorts.x65);
    vlSelfRef.__PVT__y1 = vlSymsp->vlInst.TOP.__VprimaryPorts.y1;
    vlSelfRef.__PVT__y4 = vlSymsp->vlInst.TOP.__VprimaryPorts.y4;
    vlSelfRef.__PVT__o0 = vlSymsp->vlInst.TOP.__VprimaryPorts.o0;
    vlSelfRef.__PVT__o1 = vlSymsp->vlInst.TOP.__VprimaryPorts.o1;
    vlSelfRef.__PVT__o2 = vlSymsp->vlInst.TOP.__VprimaryPorts.o2;
    vlSelfRef.__PVT__o3 = vlSymsp->vlInst.TOP.__VprimaryPorts.o3;
    vlSelfRef.__PVT__o4 = vlSymsp->vlInst.TOP.__VprimaryPorts.o4;
    vlSelfRef.__PVT__o5 = vlSymsp->vlInst.TOP.__VprimaryPorts.o5;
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
    vlSymsp->vlInst.TOP.__VprimaryPorts.o8 = vlSymsp->vlInst.TOP.__VprimaryPorts.c;
    vlSymsp->vlInst.TOP.__VprimaryPorts.o9 = ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.c) 
                                              & (~ (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.c)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.ys0 = VL_CONCAT_III(16,8,8, 
                                                            (0x000000ffU 
                                                             & VL_REPLICATE_IOI(1, 
                                                                                (1U 
                                                                                & VL_BITSEL_IIII(8, (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sa), 7U)), 8U)), (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.sa));
    VL_CONST_W_3X(96,__Vtemp_1,0x00000001,0xffffffff,0xffffffff);
    VL_CONST_W_3X(65,__Vtemp_2,0x00000001,0x00000000,0x00000000);
    VL_ADD_W(3, __Vtemp_3, __Vtemp_2, vlSymsp->vlInst.TOP.__VprimaryPorts.x65);
    VL_AND_W(3, vlSymsp->vlInst.TOP.__VprimaryPorts.y65, __Vtemp_1, __Vtemp_3);
    vlSymsp->vlInst.TOP.__VprimaryPorts.o6 = ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a) 
                                              == (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b));
    vlSymsp->vlInst.TOP.__VprimaryPorts.o7 = ((::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.a) 
                                              == (::IData)(vlSymsp->vlInst.TOP.__VprimaryPorts.b));
    vlSelfRef.__PVT__y0 = vlSymsp->vlInst.TOP.__VprimaryPorts.y0;
    vlSelfRef.__PVT__y2 = vlSymsp->vlInst.TOP.__VprimaryPorts.y2;
    vlSelfRef.__PVT__y3 = vlSymsp->vlInst.TOP.__VprimaryPorts.y3;
    vlSelfRef.__PVT__y5 = vlSymsp->vlInst.TOP.__VprimaryPorts.y5;
    vlSelfRef.__PVT__y6 = vlSymsp->vlInst.TOP.__VprimaryPorts.y6;
    vlSelfRef.__PVT__y7 = vlSymsp->vlInst.TOP.__VprimaryPorts.y7;
    vlSelfRef.__PVT__y8 = vlSymsp->vlInst.TOP.__VprimaryPorts.y8;
    vlSelfRef.__PVT__o8 = vlSymsp->vlInst.TOP.__VprimaryPorts.o8;
    vlSelfRef.__PVT__o9 = vlSymsp->vlInst.TOP.__VprimaryPorts.o9;
    vlSelfRef.__PVT__ys0 = vlSymsp->vlInst.TOP.__VprimaryPorts.ys0;
    VL_ASSIGN_W(65, vlSelfRef.__PVT__y65, vlSymsp->vlInst.TOP.__VprimaryPorts.y65);
    vlSelfRef.__PVT__o6 = vlSymsp->vlInst.TOP.__VprimaryPorts.o6;
    vlSelfRef.__PVT__o7 = vlSymsp->vlInst.TOP.__VprimaryPorts.o7;
}

VL_ATTR_COLD void Vops_t___ctor_var_reset(Vops_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vops_t___ctor_var_reset\n"); );
    Vops__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__PVT__a = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 510903276987443985ull);
    vlSelf->__PVT__b = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 16900879642891266615ull);
    vlSelf->__PVT__sa = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 12141819068343575154ull);
    vlSelf->__PVT__sb = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 6713641428952057646ull);
    vlSelf->__PVT__w = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 2482183445564601373ull);
    vlSelf->__PVT__c = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 15598372446745583797ull);
    vlSelf->__PVT__d = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 1720370409040345145ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__PVT__x65, __VscopeHash, 5565949250761147633ull);
    vlSelf->__PVT__y0 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 6954984905949551751ull);
    vlSelf->__PVT__y1 = 0U;
    ;
    vlSelf->__PVT__y2 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 5735368184179705075ull);
    vlSelf->__PVT__y3 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 2157179890692761452ull);
    vlSelf->__PVT__y4 = 0U;
    ;
    vlSelf->__PVT__y5 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 8625064187836389528ull);
    vlSelf->__PVT__y6 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 8404944756228925599ull);
    vlSelf->__PVT__y7 = VL_SCOPED_RAND_RESET_I(8, __VscopeHash, 782111197586084231ull);
    vlSelf->__PVT__y8 = VL_SCOPED_RAND_RESET_I(16, __VscopeHash, 11124929766855875143ull);
    vlSelf->__PVT__o0 = 1U;
    ;
    vlSelf->__PVT__o1 = 0U;
    ;
    vlSelf->__PVT__o2 = 1U;
    ;
    vlSelf->__PVT__o3 = 0U;
    ;
    vlSelf->__PVT__o4 = 1U;
    ;
    vlSelf->__PVT__o5 = 0U;
    ;
    vlSelf->__PVT__o6 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 7145828664774455841ull);
    vlSelf->__PVT__o7 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 12038916434808490615ull);
    vlSelf->__PVT__o8 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 18103318403592773315ull);
    vlSelf->__PVT__o9 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 2156680626102001279ull);
    vlSelf->__PVT__ys0 = VL_SCOPED_RAND_RESET_I(16, __VscopeHash, 4494510016399901666ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__PVT__y65, __VscopeHash, 6152799911246850896ull);
}
