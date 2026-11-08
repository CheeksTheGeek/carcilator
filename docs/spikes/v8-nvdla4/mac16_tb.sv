module tb;
  reg clk = 0, rstn = 0;
  reg [1023:0] dd, wd; reg [127:0] dz, wz; reg [103:0] dp, wp;
  reg [191:0] de, we; reg [63:0] dm, wm; reg dpv, dse, dss, wsv;
  wire [175:0] od [0:`NI-1]; wire on [0:`NI-1]; wire ov [0:`NI-1];
  genvar g;
  for (g = 0; g < `NI; g = g + 1) begin : m
    NV_NVDLA_CMAC_CORE_mac u(.nvdla_core_clk(clk), .nvdla_wg_clk(clk), .nvdla_core_rstn(rstn),
      .cfg_is_fp16(1'b0), .cfg_is_int16(1'b0), .cfg_is_int8(1'b1), .cfg_is_wg(1'b0), .cfg_reg_en(1'b1),
      .dat_actv_data(dd ^ {32{32'(g * 32'h01010101)}}), .dat_actv_nan(64'b0), .dat_actv_nz(dz), .dat_actv_pvld(dp), .dat_pre_exp(de), .dat_pre_mask(dm),
      .dat_pre_pvld(dpv), .dat_pre_stripe_end(dse), .dat_pre_stripe_st(dss),
      .wt_actv_data(wd ^ {32{32'(g * 32'h10101)}}), .wt_actv_nan(64'b0), .wt_actv_nz(wz), .wt_actv_pvld(wp), .wt_sd_exp(we), .wt_sd_mask(wm), .wt_sd_pvld(wsv),
      .mac_out_data(od[g]), .mac_out_nan(on[g]), .mac_out_pvld(ov[g]));
  end
  always #5 clk = ~clk;
  integer i, k; reg [63:0] acc = 0;
  initial begin
    dd = 1024'h123456789abcdef0123456789abcdef; wd = 1024'hfedcba9876543210f; dz = 128'h5555aaaa; wz = 128'h3333cccc; dp = 104'h0f0f; wp = 104'hf0f0; de = 192'h77; we = 192'h99; dm = 64'hffff0000; wm = 64'h0f0f0f0f; dpv = 0; dse = 0; dss = 0; wsv = 0;
    #23 rstn = 1;
    for (i = 0; i < `NCYC; i = i + 1) begin
      @(negedge clk);
      if (i % `EVERY == 0) begin
      dd = {dd[1019:0], dd[1023:1020]} ^ {32{i[31:0]}} ^ {dd[500:469], 992'b0}; wd = {wd[1014:0], wd[1023:1015]} ^ {32{i[31:0] + 32'h9e3779b9}};
      dz = {dz[126:0], dz[127]} ^ {4{i[31:0]}}; wz = {wz[125:0], wz[127:126]} ^ {4{i[31:0]}}; dp = {dp[102:0], dp[103]} ^ {4{i[25:0]}}; wp = {wp[100:0], wp[103:101]} ^ {4{i[25:0]}};
      dm = {dm[62:0], dm[63]} ^ {2{i[31:0]}}; wm = {wm[61:0], wm[63:62]} ^ {2{i[31:0]}}; dpv = 1; wsv = 1; dss = (i % 7 == 0); dse = (i % 7 == 6);
      de = {de[190:0], de[191]} ^ {6{i[31:0]}}; we = {we[188:0], we[191:189]} ^ {6{i[31:0]}};
      end
      @(posedge clk); #1;
      for (k = 0; k < `NI; k = k + 1) acc = acc * 6364136223846793005 + od[k][63:0] + od[k][127:64] + od[k][175:128] + ov[k];
    end
    $display("acc=%h", acc);
    $finish;
  end
endmodule
