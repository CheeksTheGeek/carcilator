// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The port connections of a function module in uc_func (every signal of the same name).
    .clk(clk), .rst(rst), .fault(fault), .hs(hs), .cfgd(cfgd), .alt_if(alt_if), .bus_rst_p(bus_rst_p), .cfg_p(cfg_p),
    .setif_p(setif_p), .setif_if(setif_if), .setif_alt(setif_alt), .halt_clr_p(halt_clr_p), .halt_clr_ep(halt_clr_ep), .ms_p(ms_p),
    .d_sel(d_sel), .d_idx(d_idx), .d_off(d_off), .d_byte(d_byte), .q_sel(q_sel), .q_idx(q_idx), .q_len(q_len),
    .cls_p(cls_p), .s_bm(s_bm), .s_req(s_req), .s_val(s_val), .s_idx(s_idx), .s_len(s_len), .cls_st(cls_st), .cls_len(cls_len),
    .cls_rdi(cls_rdi), .cls_rdb(cls_rdb), .cw_valid(cw_valid), .cw_idx(cw_idx), .cw_data(cw_data), .cw_commit_p(cw_commit_p),
    .in_st(in_st), .in_len(in_len), .in_iso(in_iso), .in_hb(in_hb), .out_st(out_st), .out_iso(out_iso), .rd_ep(rd_ep), .rd_idx(rd_idx), .rd_data(rd_data),
    .in_ack_p(in_ack_p), .in_ack_ep(in_ack_ep), .wr_valid(wr_valid), .wr_ep(wr_ep), .wr_idx(wr_idx), .wr_data(wr_data),
    .out_commit_p(out_commit_p), .out_commit_ep(out_commit_ep), .out_commit_len(out_commit_len),
    .n_if(n_if), .alt_max(alt_max), .ep_if_in(ep_if_in), .ep_if_out(ep_if_out)
