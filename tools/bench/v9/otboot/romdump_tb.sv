module tb;
  logic clk = 0, rst_n = 0;
  always #5 clk = ~clk;
  logic req = 0; logic [12:0] addr = 0;
  logic rvalid; logic [38:0] scr, clr;
  rom_ctrl_scrambled_rom #(.MemInitFile(""), .Width(39), .Depth(8192),
    .ScrNonce(top_earlgrey_rnd_cnst_pkg::RndCnstRomCtrlScrNonce), .ScrKey(top_earlgrey_rnd_cnst_pkg::RndCnstRomCtrlScrKey)) dut (
    .clk_i(clk), .rst_ni(rst_n), .req_i(req), .rom_addr_i(addr), .prince_addr_i(addr), .rvalid_o(rvalid),
    .scr_rdata_o(scr), .clr_rdata_o(clr), .cfg_i('0));
  integer fd, a;
  initial begin
    $readmemh("rom.vmem", dut.u_rom.u_prim_rom.gen_generic.u_impl_generic.mem);
    fd = $fopen("rom.hex", "w");
    #20 rst_n = 1;
    for (a = 0; a < 8192; a++) begin
      @(negedge clk); addr = a; req = 1;
      @(negedge clk); req = 0;
      repeat (6) @(negedge clk);
      $fwrite(fd, "%08x %b\n", clr[31:0], rvalid);
    end
    $fclose(fd);
    $finish;
  end
endmodule
