interface bus_if #(parameter int W = 8) (input logic clk);
  logic [W-1:0] data;
  logic valid;
  logic ready;
  modport master (output data, output valid, input ready, input clk);
  modport slave (input data, input valid, output ready, input clk);
endinterface
module producer (bus_if.master m, input logic [7:0] in);
  always_ff @(posedge m.clk) begin
    m.data <= in;
    m.valid <= 1'b1;
  end
endmodule
module consumer (bus_if.slave s, output logic [7:0] out);
  assign s.ready = 1'b1;
  always_ff @(posedge s.clk) if (s.valid) out <= s.data;
endmodule
module iface (input logic clk, input logic [7:0] in, output logic [7:0] out);
  bus_if #(.W(8)) b (.clk(clk));
  producer p (.m(b.master), .in(in));
  consumer c (.s(b.slave), .out(out));
endmodule
