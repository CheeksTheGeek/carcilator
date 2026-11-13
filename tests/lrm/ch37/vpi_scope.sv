interface bus_if #(parameter int W = 4) (input logic clk);
  logic [W-1:0] data;
  logic vld;
  modport mp (input data, output vld, input clk);
  task automatic itk(input int a); data = a[W-1:0]; endtask
  function automatic int ifn(input int x); return x + 1; endfunction
endinterface
module leaf #(parameter int P = 3) (input logic [P-1:0] i, output logic o);
  assign o = ^i;
endmodule
module t;
  parameter int P = 7;
  localparam logic [3:0] LP = 4'hA;
  logic clk = 0;
  wire w1;
  assign w1 = clk;
  event ev;
  event evs [2];
  bus_if #(.W(8)) bi (.clk(clk));
  logic [4:0] i5 [2];
  logic o1 [2];
  leaf #(.P(5)) ls [2] (.i(i5), .o(o1));
  task automatic tk(input int a, output int b);
    b = a;
  endtask
  function automatic int fn(input int a);
    return a * 2;
  endfunction
  always @(posedge clk) begin : named_blk
    logic nv;
    nv = 1;
  end
  clocking cb @(posedge clk); input w1; endclocking
  int r;
  initial begin
    i5[0] = 5'd1; i5[1] = 5'd2;
    tk(3, r);
    r = fn(r);
    bi.itk(2);
    -> ev;
    -> evs[1];
    #1 clk = 1;
    #10 $finish;
  end
endmodule
