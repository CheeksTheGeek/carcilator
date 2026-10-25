// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

void Vwidth_t___ico_comb__TOP__t__0(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__0\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a1 = vlSymsp->vlInst.TOP.__VprimaryPorts.a1;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y1 = vlSymsp->vlInst.TOP.__VprimaryPorts.a1;
    vlSelfRef.__PVT__y1 = vlSymsp->vlInst.TOP.__VprimaryPorts.y1;
}

void Vwidth_t___ico_comb__TOP__t__1(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__1\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__b1 = vlSymsp->vlInst.TOP.__VprimaryPorts.b1;
}

void Vwidth_t___ico_comb__TOP__t__2(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__2\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a32 = vlSymsp->vlInst.TOP.__VprimaryPorts.a32;
}

void Vwidth_t___ico_comb__TOP__t__3(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__3\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__b32 = vlSymsp->vlInst.TOP.__VprimaryPorts.b32;
}

void Vwidth_t___ico_comb__TOP__t__4(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__4\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a33 = vlSymsp->vlInst.TOP.__VprimaryPorts.a33;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y33 = vlSymsp->vlInst.TOP.__VprimaryPorts.a33;
    vlSelfRef.__PVT__y33 = vlSymsp->vlInst.TOP.__VprimaryPorts.y33;
}

void Vwidth_t___ico_comb__TOP__t__5(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__5\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__a64 = vlSymsp->vlInst.TOP.__VprimaryPorts.a64;
    vlSymsp->vlInst.TOP.__VprimaryPorts.y64 = (0x000000000000001bULL 
                                               + vlSymsp->vlInst.TOP.__VprimaryPorts.a64);
    vlSelfRef.__PVT__y64 = vlSymsp->vlInst.TOP.__VprimaryPorts.y64;
}

void Vwidth_t___ico_comb__TOP__t__6(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__6\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__b64 = vlSymsp->vlInst.TOP.__VprimaryPorts.b64;
}

void Vwidth_t___ico_comb__TOP__t__7(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__7\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::VlWide<3>/*95:0*/ __Vtemp_1;
    // Body
    VL_ASSIGN_W(65, vlSelfRef.__PVT__a65, vlSymsp->vlInst.TOP.__VprimaryPorts.a65);
    VL_CONST_W_3X(65,__Vtemp_1,0x00000001,0x00000000,0x00000002);
    VL_OR_W(3, vlSymsp->vlInst.TOP.__VprimaryPorts.y65, __Vtemp_1, vlSymsp->vlInst.TOP.__VprimaryPorts.a65);
    VL_ASSIGN_W(65, vlSelfRef.__PVT__y65, vlSymsp->vlInst.TOP.__VprimaryPorts.y65);
}

void Vwidth_t___ico_comb__TOP__t__8(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__8\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    VL_ASSIGN_W(128, vlSelfRef.__PVT__a128, vlSymsp->vlInst.TOP.__VprimaryPorts.a128);
}

void Vwidth_t___ico_comb__TOP__t__9(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__9\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::VlWide<4>/*127:0*/ __Vtemp_1;
    // Body
    VL_ASSIGN_W(128, vlSelfRef.__PVT__b128, vlSymsp->vlInst.TOP.__VprimaryPorts.b128);
    VL_CONST_W_4X(128,__Vtemp_1,0x00000010,0x00000000,0x00000000,0x00000020);
    VL_OR_W(4, vlSymsp->vlInst.TOP.__VprimaryPorts.y128, __Vtemp_1, vlSymsp->vlInst.TOP.__VprimaryPorts.b128);
    VL_ASSIGN_W(128, vlSelfRef.__PVT__y128, vlSymsp->vlInst.TOP.__VprimaryPorts.y128);
}

void Vwidth_t___ico_comb__TOP__t__10(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__10\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__s32 = vlSymsp->vlInst.TOP.__VprimaryPorts.s32;
    vlSymsp->vlInst.TOP.__VprimaryPorts.ys32 = (((vlSymsp->vlInst.TOP.__VprimaryPorts.s32 
                                                  - (::IData)(0xfffffffcU)) 
                                                 + vlSymsp->vlInst.TOP.__VprimaryPorts.s32) 
                                                + (- 
                                                   (- vlSymsp->vlInst.TOP.__VprimaryPorts.s32)));
    vlSelfRef.__PVT__ys32 = vlSymsp->vlInst.TOP.__VprimaryPorts.ys32;
}

void Vwidth_t___ico_comb__TOP__t__11(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__11\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__PVT__s64 = vlSymsp->vlInst.TOP.__VprimaryPorts.s64;
    vlSymsp->vlInst.TOP.__VprimaryPorts.ys64 = ((vlSymsp->vlInst.TOP.__VprimaryPorts.s64 
                                                 + vlSymsp->vlInst.TOP.__VprimaryPorts.s64) 
                                                - 8ULL);
    vlSelfRef.__PVT__ys64 = vlSymsp->vlInst.TOP.__VprimaryPorts.ys64;
}

void Vwidth_t___ico_comb__TOP__t__12(Vwidth_t* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+      Vwidth_t___ico_comb__TOP__t__12\n"); );
    Vwidth__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSymsp->vlInst.TOP.__VprimaryPorts.y32 = ((vlSymsp->vlInst.TOP.__VprimaryPorts.a32 
                                                + vlSymsp->vlInst.TOP.__VprimaryPorts.a32) 
                                               + vlSymsp->vlInst.TOP.__VprimaryPorts.b32);
    vlSelfRef.__PVT__y32 = vlSymsp->vlInst.TOP.__VprimaryPorts.y32;
}
