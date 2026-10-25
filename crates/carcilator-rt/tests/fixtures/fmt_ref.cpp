// Golden generator for the "ref_" cases in tests/fmt.rs: calls the REAL 5.053 runtime
// formatter (VL_SFORMATF_N_NX) directly. Used where installed 5.032 differs or where the
// SV frontend cannot produce the argument shape (enum, %u/%z, wide %e, strings, scopes).
// Build as for rng_ref.cpp. Output: "<label>\t<hex bytes of the result>" per line.
#include "verilated.h"
#define VERILATOR_VERILATED_CPP_
#include "verilated_imp.h"
#include <cstdio>
#include <string>

static void out(const char* label, const std::string& s) {
    printf("%s\t", label);
    for (unsigned char c : s) printf("%02x", c);
    printf("\n");
}

int main() {
    VerilatedContext ctx;
    ctx.timeunit(-9);
    ctx.timeprecision(-12);
    const std::string hello = "hello";
    const std::string name = "ENUM_B";
    const std::string empty;
    const double r = 3.14159;
    VlWide<4> w4;
    w4[0] = 0x89abcdef; w4[1] = 0x01234567; w4[2] = 0xfedcba98; w4[3] = 0x00000001;
    VlWide<4> ws;  // -123456789 as 100-bit signed
    ws[0] = 0xf8a432eb; ws[1] = 0xffffffff; ws[2] = 0xffffffff; ws[3] = 0xf;
    out("real_h", VL_SFORMATF_N_NX("%h", 1, 'D', r));
    out("real_x_w", VL_SFORMATF_N_NX("%0h", 1, 'D', r));
    out("real_s", VL_SFORMATF_N_NX("%s", 1, 'D', r));
    out("real_d", VL_SFORMATF_N_NX("%d", 1, 'D', 2.5));
    out("real_d_neg", VL_SFORMATF_N_NX("%d", 1, 'D', -2.5));
    out("real_p", VL_SFORMATF_N_NX("%p", 1, 'D', r));
    out("real_g", VL_SFORMATF_N_NX("%g", 1, 'D', 1e10));
    out("real_t", VL_SFORMATF_N_NX("%t", 3, 'T', -9, 'D', 1.5));
    out("str_p", VL_SFORMATF_N_NX("%p", 1, 'S', &hello));
    out("str_x", VL_SFORMATF_N_NX("%x", 1, 'S', &hello));
    out("str_0x", VL_SFORMATF_N_NX("%0x", 1, 'S', &hello));
    out("str_4x", VL_SFORMATF_N_NX("%4x", 1, 'S', &hello));
    out("str_d", VL_SFORMATF_N_NX("%d", 1, 'S', &hello));
    out("str_10s", VL_SFORMATF_N_NX("%10s", 1, 'S', &hello));
    out("str_neg10s", VL_SFORMATF_N_NX("%-10s|", 1, 'S', &hello));
    out("complex_p", VL_SFORMATF_N_NX("%p", 1, '!', &hello));
    out("complex_d", VL_SFORMATF_N_NX("%d", 1, '!', &hello));
    out("enum_p", VL_SFORMATF_N_NX("%p", 2, 'E', 8, (IData)2, 'S', &name));
    out("enum_s", VL_SFORMATF_N_NX("%s", 2, 'E', 8, (IData)2, 'S', &name));
    out("enum_d", VL_SFORMATF_N_NX("%d", 2, 'E', 8, (IData)2, 'S', &name));
    out("enum_p_noname", VL_SFORMATF_N_NX("%p", 2, 'E', 8, (IData)2, 'S', &empty));
    out("enum_0p_noname", VL_SFORMATF_N_NX("%0p", 2, 'E', 8, (IData)2, 'S', &empty));
    out("enum_sd_signed", VL_SFORMATF_N_NX("%d", 2, 'F', 8, (IData)0xfe, 'S', &name));
    out("enum_0d", VL_SFORMATF_N_NX("%0d", 2, 'E', 16, (IData)5, 'S', &name));
    out("int_p", VL_SFORMATF_N_NX("%p", 1, '#', 8, (IData)0xa5));
    out("int_0p", VL_SFORMATF_N_NX("%0p", 1, '#', 8, (IData)0xa5));
    out("int_u", VL_SFORMATF_N_NX("%u", 1, '#', 32, (IData)0x04030201));
    out("int_u_q", VL_SFORMATF_N_NX("%u", 1, '#', 40, (QData)0x0504030201ULL));
    out("int_z", VL_SFORMATF_N_NX("%z", 1, '#', 8, (IData)0xa5));
    out("int_z_w", VL_SFORMATF_N_NX("%z", 1, '#', 100, w4.data()));
    out("wide_d", VL_SFORMATF_N_NX("%d", 1, '#', 100, w4.data()));
    out("wide_sd", VL_SFORMATF_N_NX("%d", 1, '~', 100, ws.data()));
    out("wide_h", VL_SFORMATF_N_NX("%h", 1, '#', 100, w4.data()));
    out("wide_o", VL_SFORMATF_N_NX("%o", 1, '#', 100, w4.data()));
    out("wide_b", VL_SFORMATF_N_NX("%b", 1, '#', 100, w4.data()));
    out("wide_e", VL_SFORMATF_N_NX("%e", 1, '#', 100, w4.data()));
    out("wide_f", VL_SFORMATF_N_NX("%f", 1, '~', 100, ws.data()));
    out("wide_g", VL_SFORMATF_N_NX("%g", 1, '#', 100, w4.data()));
    out("int_e_signed", VL_SFORMATF_N_NX("%e", 1, '~', 8, (IData)0xfb));
    out("v_3", VL_SFORMATF_N_NX("%v", 1, '#', 3, (IData)5));
    out("c_wide", VL_SFORMATF_N_NX("%c", 1, '#', 100, w4.data()));
    out("too_few", VL_SFORMATF_N_NX("%d %d", 1, '#', 8, (IData)5));
    out("bad_escape", VL_SFORMATF_N_NX("%y %q", 0));
    out("lib", VL_SFORMATF_N_NX("%l", 0));
    out("scope_m", VL_SFORMATF_N_NX("%m", 1, 'M', "top.t", "sub"));
    out("scope_m_noscope", VL_SFORMATF_N_NX("%m", 1, 'M', "top", ""));
    out("scope_m_nomod", VL_SFORMATF_N_NX("%m", 1, 'M', "", "sub"));
    out("no_scope", VL_SFORMATF_N_NX("%m", 0));
    out("bigtime", VL_SFORMATF_N_NX("%t", 2, 'T', -9, '#', 64, (QData)0xffffffffffffffffULL));
    out("time_ps", VL_SFORMATF_N_NX("%t", 2, 'T', -12, '#', 64, (QData)1234567));
    out("time_w5", VL_SFORMATF_N_NX("%5t|", 2, 'T', -9, '#', 64, (QData)7));
    out("time_left", VL_SFORMATF_N_NX("%-5t|", 2, 'T', -9, '#', 64, (QData)7));
    out("time_0", VL_SFORMATF_N_NX("%0t|", 2, 'T', -9, '#', 64, (QData)7));
    out("pct_only", VL_SFORMATF_N_NX("100%%", 0));
    out("zero_width_x", VL_SFORMATF_N_NX("%0x|%0b|%0o|%0d", 4, '#', 16, (IData)0xf, '#', 16, (IData)5, '#', 16, (IData)9, '#', 16, (IData)0));
    // $timeformat(-6, 3, "us", 12) then %t
    ctx.impp()->timeFormatUnits(-6);
    ctx.impp()->timeFormatPrecision(3);
    ctx.impp()->timeFormatSuffix("us");
    ctx.impp()->timeFormatWidth(12);
    out("tf_int", VL_SFORMATF_N_NX("%t", 2, 'T', -9, '#', 64, (QData)1500));
    out("tf_real", VL_SFORMATF_N_NX("%t", 2, 'T', -9, 'D', 1500.0));
    out("tf_bigint", VL_SFORMATF_N_NX("%t", 2, 'T', 3, '#', 64, (QData)0xffffffffffffffffULL));
    return 0;
}
