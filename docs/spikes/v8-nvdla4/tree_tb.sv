// N copies of the NVDLA adder tree (NV_DW02_tree 8 x 36), fed with changing data every cycle
// (ACT=1) or every ACT_EVERY cycles.
module tb;
  reg clk = 0;
  reg [287:0] din = 288'h123456789abcdef;
  wire [35:0] o0 [0:`NT-1];
  wire [35:0] o1 [0:`NT-1];
  genvar g;
  for (g = 0; g < `NT; g = g + 1) begin : t
    NV_DW02_tree #(.num_inputs(8), .input_width(36)) u (.INPUT(din ^ {8{36'(g * 36'h10101)}}), .OUT0(o0[g]), .OUT1(o1[g]));
  end
  always #5 clk = ~clk;
  integer i, k; reg [63:0] acc = 0;
  initial begin
    for (i = 0; i < `NCYC; i = i + 1) begin
      @(negedge clk);
      if (i % `EVERY == 0) din = {din[286:0], din[287]} ^ {9{i[31:0]}};
      @(posedge clk); #1;
      for (k = 0; k < `NT; k = k + 1) acc = acc * 6364136223846793005 + o0[k] + o1[k];
    end
    $display("acc=%h", acc);
    $finish;
  end
endmodule
