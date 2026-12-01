#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the SystemVerilog shell of one GDDR7 channel (JESD239F Table 155 pins) around the Carcilator foreign core
(crates/gddr7-carc), plus the foreign declaration of the testbench codec.

PAM3 pins in SV (defined here, docs/ref/gddr7/pinout.md): every PAM3 pin (DQ0..DQ9, DQE, ERR) is a 2-bit level code
    2'b11 = +1 (H, 100 % VDDQ)   2'b01 = 0 (75 %)   2'b00 = -1 (L, 50 %)   2'b10 = invalid (unknown: what the model drives for X)
(JESD239F §2.9.1 Table 4). The DQ pins of the channel are `inout [19:0] DQ_LV` (pin p = bits [2p+1:2p]) and `inout [1:0] DQE_LV`;
ERR is `output [1:0] ERR_LV` (high impedance before the first CSP). NRZ pins use 2'b11 (H) and 2'b00 (L). An undriven (z) bit is read as unknown.
RCK_t / RCK_c are plain outputs (z while off). The shell has no `inout` splitting problem: the core reads the resolved net and drives
`po` (levels + output enables), the shell gates it with the enables.

Usage: gen_shell.py --density <Gb> --twck <ps> [--fast-init <ps>] [--name gddr7_chan] [-o shell.sv]
"""
import argparse
import sys

ap = argparse.ArgumentParser()
ap.add_argument('--density', type=int, default=16)
ap.add_argument('--twck', type=int, default=143)
ap.add_argument('--fast-init', type=int, default=100000)
ap.add_argument('--name', default='gddr7_chan')
ap.add_argument('-o', default='-')
a = ap.parse_args()
if a.density not in (4, 6, 8, 12, 16, 24, 32):
    sys.exit('gen_shell: density must be 4, 6, 8, 12, 16, 24 or 32 Gb per channel')

out = []
P = out.append
P('// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.')
P(f'// JESD239F GDDR7 channel: {a.density} Gb, tWCK {a.twck} ps. Pins per Table 155 (docs/ref/gddr7/pinout.md); PAM3 pins are 2-bit level codes (see gen_shell.py).')
P('`timescale 1ps/1ps')
P('')
P('(* carc_foreign = "gddr7_carc::Gddr7Channel" *)')
P('module gddr7_core #(parameter int TWCK_PS = 143, parameter int DENSITY_GB = 16, parameter int FAST_INIT_PS = 0) (')
P('  input reset_n, input wck_t, input wck_c, input [4:0] ca, input [21:0] dq, output [39:0] po')
P(');')
P('endmodule')
P('')
P('(* carc_foreign = "gddr7_carc::Gddr7Codec" *)')
P('module gddr7_codec_core (')
P('  input [255:0] enc_d, input [1:0] enc_md, input enc_crc, input [1:0] enc_dpp, output [351:0] enc_w,')
P('  input [351:0] dec_w, output [255:0] dec_d, output [7:0] dec_f,')
P('  output [575:0] enc_nw, input [575:0] dec_nw, output [255:0] dec_nd, output [7:0] dec_nf,')
P('  input [4:0] fr_row_kind, input [31:0] fr_row_a0, input [31:0] fr_row_a1, input [4:0] fr_col_kind, input [31:0] fr_col_a0, input [31:0] fr_col_a1,')
P('  input fr_cabi, input fr_par, output [39:0] fr_out, output [1:0] fr_n')
P(');')
P('endmodule')
P('')
P(f'module {a.name} #(parameter int TWCK_PS = {a.twck}, parameter int DENSITY_GB = {a.density}, parameter int FAST_INIT_PS = {a.fast_init}) (')
P('  input RESET_n, input WCK_t, input WCK_c, input [4:0] CA,')
P('  output RCK_t, output RCK_c,')
P('  inout [19:0] DQ_LV, inout [1:0] DQE_LV, output [1:0] ERR_LV')
P(');')
P('  wire [39:0] po;')
P('  gddr7_core #(.TWCK_PS(TWCK_PS), .DENSITY_GB(DENSITY_GB), .FAST_INIT_PS(FAST_INIT_PS)) core (')
P('    .reset_n(RESET_n), .wck_t(WCK_t), .wck_c(WCK_c), .ca(CA), .dq({DQE_LV, DQ_LV}), .po(po));')
P('  genvar p;')
P('  generate for (p = 0; p < 10; p = p + 1) begin : g_dq')
P("    assign DQ_LV[2*p +: 2] = po[22 + p] ? po[2*p +: 2] : 2'bzz;")
P('  end endgenerate')
P("  assign DQE_LV = po[32] ? po[21:20] : 2'bzz;")
P("  assign ERR_LV = po[35] ? po[34:33] : 2'bzz;")
P("  assign RCK_t = po[38] ? po[36] : 1'bz;")
P("  assign RCK_c = po[39] ? po[37] : 1'bz;")
P('endmodule')
text = '\n'.join(out) + '\n'
if a.o == '-':
    sys.stdout.write(text)
else:
    open(a.o, 'w').write(text)
