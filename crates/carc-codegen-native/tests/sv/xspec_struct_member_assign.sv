// Continuous assignments copy single bits of an always_comb-driven struct into members of a wide
// packed-struct output port. The inputs are X at first and then 0: every copied member must
// follow (LRM 10.3.2: a continuous assignment updates when its right-hand side changes; X to 0 is
// a change).
typedef struct packed {
  logic [3099:0] pad;
  logic req;
  logic wr;
  logic [3069:0] pad2;
} out_t;

module dut (input logic en, input logic wr_i, input logic [15:0] addr, output out_t o);
  typedef struct packed {
    logic [99:0] other;
    logic msg;
    logic key;
    logic [107:0] other2;
  } strb_t;
  strb_t strb;
  always_comb begin
    strb = '0;
    for (int i = 0; i < 100; i++) strb.other[i] = en & (addr == 16'(i));
    strb.msg = en & (addr >= 16'h9080) & (addr <= 16'h909f);
    strb.key = en & wr_i & (addr == 16'h9000);
  end
  assign o.pad = '0;
  assign o.req = strb.msg;
  assign o.wr = strb.key;
  assign o.pad2 = '0;
endmodule

module top;
  logic en, wr_i;
  logic [15:0] addr;
  out_t o;
  dut d (.en, .wr_i, .addr, .o);
  wire ack = o.req & ~o.wr;
  initial begin
    #10 $display("t=%0t req=%b wr=%b ack=%b", $time, o.req, o.wr, ack);
    en = 1'b0; wr_i = 1'b0; addr = 16'h0;
    #10 $display("t=%0t req=%b wr=%b ack=%b", $time, o.req, o.wr, ack);
    addr = 16'h9080; en = 1'b1;
    #10 $display("t=%0t req=%b wr=%b ack=%b", $time, o.req, o.wr, ack);
    $finish;
  end
endmodule
