// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The descriptor answers of a function module, from the ROM functions of its uc_*_rom.svh (included before this file).
  assign d_byte = (d_sel == 4'd1) ? rom_dev(1'b0, d_off) :
                  (d_sel == 4'd2) ? rom_cfg({VARIANT[1:0], hs}, d_off) :
                  (d_sel == 4'd4) ? rom_str(d_idx[2:0], d_off) :
                  (d_sel == 4'd5) ? rom_ifd(d_idx, d_off) : 8'h00;
  assign q_len  = (q_sel == 4'd1) ? rom_dev_len(1'b0) :
                  (q_sel == 4'd2) ? ((q_idx == 8'd0) ? rom_cfg_len({VARIANT[1:0], hs}) : 12'd0) :
                  (q_sel == 4'd4) ? ((q_idx < 8'd8) ? rom_str_len(q_idx[2:0]) : 12'd0) :
                  (q_sel == 4'd5) ? rom_ifd_len(q_idx) : 12'd0;
