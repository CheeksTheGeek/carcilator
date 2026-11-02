// A design for the Rust VPI API: every kind of public variable a testbench reads or writes.
// Run with --public-flat-rw. The twin C++ testbench is t_rsvpi_values.cpp.
module t (
    input clk
);
  parameter int P = 7;
  reg [7:0] r8 /*verilator forceable*/ = 8'hA5;
  reg signed [15:0] s16 = -16'sd3;
  reg [69:0] wide = 70'h2_1234_5678_9abc_def0;
  reg [3:0] mem[1:3] = '{4'h1, 4'h2, 4'h3};
  bit b1 = 1'b1;
  real rl = 1.5;
  reg [2:0] cnt = 0;


  always @(posedge clk) begin
    cnt <= cnt + 1;
    if (cnt == 6) begin
      $write("*-* All Finished *-*\n");
      $finish;
    end
  end
endmodule
