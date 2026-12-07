module shell #(parameter int Node = 0) (input logic Clk, input logic [159:0] LinkIn, output logic [159:0] LinkOut);
  import "DPI-C" function void toy_clock(input int node, input logic [159:0] link_in, output logic [159:0] link_out);
  logic [159:0] o = '0;
  assign LinkOut = o;
  always @(posedge Clk) begin
    logic [159:0] t;
    toy_clock(Node, LinkIn, t);
    o = t;
  end
endmodule
module top;
  logic Clk = 0;
  always #2 Clk = ~Clk;
  logic [159:0] down, up, idown = '0, iup = '0;
  always @(negedge Clk) begin idown <= down; iup <= up; end
  shell #(0) host (.Clk(Clk), .LinkIn(iup),   .LinkOut(down));
  shell #(1) ep   (.Clk(Clk), .LinkIn(idown), .LinkOut(up));
  int n = 0;
  always @(negedge Clk) begin
    n <= n + 1;
    if (n < 6) $display("t=%0t host lane0=%0d lane15=%0d ep lane0=%0d", $time, down[9:0], down[159:150], up[9:0]);
    if (n == 20) begin $display("t=%0t host lane0=%0d ep lane0=%0d", $time, down[9:0], up[9:0]); $finish; end
  end
endmodule
