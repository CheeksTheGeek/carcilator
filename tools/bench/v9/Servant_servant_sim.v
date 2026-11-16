`default_nettype none
module servant_sim
  (input wire	      wb_clk,
   input wire	      wb_rst,
   output wire [31:0] pc_adr,
   output wire	      pc_vld,
   output wire	      q);

   parameter memfile = "";
   parameter memsize = 8192;
   parameter width = 1;
   parameter with_csr = 1;
   parameter compressed = 0;
   parameter align = compressed;

   localparam iterations_addr = memsize/4 - 1;

   integer iterations;
   integer zi;

   initial begin
      // Power-up state the RTL never initialises (LRM 6.8: a four-state variable starts at X). Verilator's two-state
      // model starts them at 0 and the Zephyr firmware (phil) depends on it: (1) the RAM word after the image end is read
      // before it is written (the image has 7871 words of an 8192-word RAM); (2) `mstatus_mpie` is "not readable or writable from
      // sw" (serv_csr.v) and the firmware's first `mret` copies it into `mstatus_mie`, which gates `timer_irq`, so with mpie = X
      // the interrupt decision is X and the core never reaches the first UART character. Both are set to 0 here, as the
      // two-state reference has them.
      for (zi = 0; zi < memsize/4; zi = zi + 1) dut.ram.mem[zi] = 0;
      dut.cpu.cpu.gen_csr.csr.mstatus_mpie = 1'b0;
      $readmemh("program.hex", dut.ram.mem);
      if ($value$plusargs("iterations=%d", iterations)) begin
         $display("Iterations: %0d", iterations);
         dut.ram.mem[iterations_addr] = iterations;
      end
   end

   servant
     #(.memfile  (memfile),
       .memsize  (memsize),
       .width    (width),
       .debug    (1'b1),
       .sim      (1),
       .with_csr (with_csr),
       .compress (compressed[0:0]),
       .align    (align[0:0]))
   dut(wb_clk, wb_rst, q);

   assign pc_adr = dut.wb_mem_adr;
   assign pc_vld = dut.wb_mem_ack;

endmodule
