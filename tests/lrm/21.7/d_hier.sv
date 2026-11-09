// Engine parity: generate loops, an interface, arrays (memories are not dumped), reals, events,
// a tri-state bus with x/z, packed structs.
`timescale 1ns/1ps
interface bus_if(input logic clk);
  logic [7:0] data;
  logic valid;
  modport m(output data, valid);
endinterface
module cellm #(parameter ID = 0) (input logic clk, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] mem [0:3];
  real acc;
  event tick;
  initial begin acc = 0.0; q = 0; end
  always @(posedge clk) begin
    q <= d + ID;
    mem[d[1:0]] <= d;
    acc = acc + 0.25 * ID;
    -> tick;
  end
endmodule
module top;
  logic clk = 0;
  logic [3:0] d = 0;
  wire [3:0] q [0:2];
  wire [3:0] tri_bus;
  logic en = 0;
  reg [3:0] drv = 4'b10z1;
  struct packed { logic [1:0] hi; logic [1:0] lo; } st;
  bus_if bi(clk);
  genvar g;
  generate
    for (g = 0; g < 3; g = g + 1) begin : gen
      cellm #(.ID(g)) u(.clk(clk), .d(d), .q(q[g]));
    end
  endgenerate
  assign tri_bus = en ? drv : 4'bz;
  always #5 clk = ~clk;
  initial begin
    $dumpfile("d_hier.vcd");
    $dumpvars;
    st = 4'b01x1;
    bi.data = 8'h5a; bi.valid = 1;
    repeat (6) begin
      #10 d = d + 3;
      en = ~en;
      bi.data = bi.data + 1;
      st = {st[1:0], st[3:2]};
    end
    #3 $dumpoff;
    #10 d = 9;
    #10 $dumpon;
    #10 $dumpall;
    #10 $finish;
  end
endmodule
