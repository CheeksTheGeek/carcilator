// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

VL_ATTR_COLD void Vwidth_t___stl_comb__TOP__t__0(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___stl_comb__TOP__t__0\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::VlWide<3>/*95:0*/ __Vtemp_1;
    ::VlWide<4>/*127:0*/ __Vtemp_2;
    // Body
    vlSelfRef.__PVT__a1 = vlSymsp->vlInst.TOP.__VprimaryPorts.a1;
    vlSelfRef.__PVT__b1 = vlSymsp->vlInst.TOP.__VprimaryPorts.b1;
    vlSelfRef.__PVT__a32 = vlSymsp->vlInst.TOP.__VprimaryPorts.a32;
    vlSelfRef.__PVT__b32 = vlSymsp->vlInst.TOP.__VprimaryPorts.b32;
    vlSelfRef.__PVT__a33 = vlSymsp->vlInst.TOP.__VprimaryPorts.a33;
    vlSelfRef.__PVT__a64 = vlSymsp->vlInst.TOP.__VprimaryPorts.a64;
    vlSelfRef.__PVT__b64 = vlSymsp->vlInst.TOP.__VprimaryPorts.b64;
    VL_ASSIGN_W(65, vlSelfRef.__PVT__a65, vlSymsp->vlInst.TOP.__VprimaryPorts.a65);
    VL_ASSIGN_W(128, vlSelfRef.__PVT__a128, vlSymsp->vlInst.TOP.__VprimaryPorts.a128);
    VL_ASSIGN_W(128, vlSelfRef.__PVT__b128, vlSymsp->vlInst.TOP.__VprimaryPorts.b128);
    vlSelfRef.__PVT__s32 = vlSymsp->vlInst.TOP.__VprimaryPorts.s32;
    vlSelfRef.__PVT__s64 = vlSymsp->vlInst.TOP.__VprimaryPorts.s64;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y1 = vlSymsp->vlInst.TOP.__VprimaryPorts.a1;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y33 = vlSymsp->vlInst.TOP.__VprimaryPorts.a33;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y64 = (0x000000000000001bULL 
                                               + vlSymsp->vlInst.TOP.__VprimaryPorts.a64);
    VL_CONST_W_3X(65,__Vtemp_1,0x00000001,0x00000000,0x00000002);
    VL_OR_W(3, vlSymsp->vlInst.TOP.__VprimaryPorts.y65, __Vtemp_1, vlSymsp->vlInst.TOP.__VprimaryPorts.a65);
    VL_CONST_W_4X(128,__Vtemp_2,0x00000010,0x00000000,0x00000000,0x00000020);
    VL_OR_W(4, vlSymsp->vlInst.TOP.__VprimaryPorts.y128, __Vtemp_2, vlSymsp->vlInst.TOP.__VprimaryPorts.b128);
    vlSymsp->vlInst.TOP.__VprimaryPorts.ys32 = (((vlSymsp->vlInst.TOP.__VprimaryPorts.s32 
                                                  - (::IData)(0xfffffffcU)) 
                                                 + vlSymsp->vlInst.TOP.__VprimaryPorts.s32) 
                                                + (- 
                                                   (- vlSymsp->vlInst.TOP.__VprimaryPorts.s32)));
    vlSymsp->vlInst.TOP.__VprimaryPorts.ys64 = ((vlSymsp->vlInst.TOP.__VprimaryPorts.s64 
                                                 + vlSymsp->vlInst.TOP.__VprimaryPorts.s64) 
                                                - 8ULL);
    vlSymsp->vlInst.TOP.__VprimaryPorts.y32 = ((vlSymsp->vlInst.TOP.__VprimaryPorts.a32 
                                                + vlSymsp->vlInst.TOP.__VprimaryPorts.a32) 
                                               + vlSymsp->vlInst.TOP.__VprimaryPorts.b32);
    vlSelfRef.__PVT__y1 = vlSymsp->vlInst.TOP.__VprimaryPorts.y1;
    vlSelfRef.__PVT__y33 = vlSymsp->vlInst.TOP.__VprimaryPorts.y33;
    vlSelfRef.__PVT__y64 = vlSymsp->vlInst.TOP.__VprimaryPorts.y64;
    VL_ASSIGN_W(65, vlSelfRef.__PVT__y65, vlSymsp->vlInst.TOP.__VprimaryPorts.y65);
    VL_ASSIGN_W(128, vlSelfRef.__PVT__y128, vlSymsp->vlInst.TOP.__VprimaryPorts.y128);
    vlSelfRef.__PVT__ys32 = vlSymsp->vlInst.TOP.__VprimaryPorts.ys32;
    vlSelfRef.__PVT__ys64 = vlSymsp->vlInst.TOP.__VprimaryPorts.ys64;
    vlSelfRef.__PVT__y32 = vlSymsp->vlInst.TOP.__VprimaryPorts.y32;
}

VL_ATTR_COLD void Vwidth_t___ctor_var_reset(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ctor_var_reset\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    const uint64_t __VscopeHash = VL_MURMUR64_HASH(vlSelf->vlNamep);
    vlSelf->__PVT__a1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 17885462169741112028ull);
    vlSelf->__PVT__b1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 16050357274486017748ull);
    vlSelf->__PVT__a32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 8182655363289387084ull);
    vlSelf->__PVT__b32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 512281595318465383ull);
    vlSelf->__PVT__a33 = VL_SCOPED_RAND_RESET_Q(33, __VscopeHash, 1915482561778153632ull);
    vlSelf->__PVT__a64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 10796914987831142057ull);
    vlSelf->__PVT__b64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 9340292202783580658ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__PVT__a65, __VscopeHash, 5501438157958543548ull);
    VL_SCOPED_RAND_RESET_W(128, vlSelf->__PVT__a128, __VscopeHash, 10163693402374068050ull);
    VL_SCOPED_RAND_RESET_W(128, vlSelf->__PVT__b128, __VscopeHash, 11024385638101049673ull);
    vlSelf->__PVT__s32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 1957848296771695820ull);
    vlSelf->__PVT__s64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 7430723157541203489ull);
    vlSelf->__PVT__y1 = VL_SCOPED_RAND_RESET_I(1, __VscopeHash, 4698530864673795457ull);
    vlSelf->__PVT__y32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 17527260596394710003ull);
    vlSelf->__PVT__y33 = VL_SCOPED_RAND_RESET_Q(33, __VscopeHash, 10696599021340783812ull);
    vlSelf->__PVT__y64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 13229954897142901561ull);
    VL_SCOPED_RAND_RESET_W(65, vlSelf->__PVT__y65, __VscopeHash, 6152799911246850896ull);
    VL_SCOPED_RAND_RESET_W(128, vlSelf->__PVT__y128, __VscopeHash, 8730375162094995075ull);
    vlSelf->__PVT__ys32 = VL_SCOPED_RAND_RESET_I(32, __VscopeHash, 15134771404001987384ull);
    vlSelf->__PVT__ys64 = VL_SCOPED_RAND_RESET_Q(64, __VscopeHash, 4731764254787865698ull);
}
