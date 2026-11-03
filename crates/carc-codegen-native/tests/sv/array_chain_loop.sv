// A chain through the elements of one unpacked wire array, written against the direction of the
// data flow (the PLIC read-data chains of the C906): the array is one slot, so the schedule sees a
// combinational loop, proves it free of feedback and has to settle it. An array write marks no
// reader before the writer, so the chain must keep its iterated settle loop in the activity-driven
// evaluation; the result must equal the interpreter.
module t;
  reg clk = 0;
  reg [7:0] x = 8'd1;
  reg [31:0] sum = 0;
  integer cyc = 0;
  wire [7:0] chain[0:4];
  assign chain[4] = chain[3] + 8'd3;
  assign chain[3] = chain[2] ^ 8'h5a;
  assign chain[2] = chain[1] + 8'd2;
  assign chain[1] = chain[0] + 8'd1;
  assign chain[0] = x;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x <= x + 8'd7;
    cyc <= cyc + 1;
    sum <= sum * 31 + {24'b0, chain[4]};
    if (cyc == 40) begin
      $display("sum=%h last=%h", sum, chain[4]);
      $finish;
    end
  end
endmodule
