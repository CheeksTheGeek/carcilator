// OpenTitan's TL-UL socket shape (lane v9-xarrf): a module whose output PORT is an unpacked array of
// four-state packed structs, driven element by element, read by static units of the parent and
// by a clocked unit. The array must be a native two-plane field (a unit that touches a field that is
// not native goes to the event kernel and drags its readers along), with X on one element.
typedef struct packed { logic valid; logic [2:0] op; logic [7:0] addr; logic [7:0] data; } tl_t;
module sock #(parameter int N = 4) (input tl_t h, input logic [7:0] sel, output tl_t u_o [N]);
  for (genvar i = 0; i < N; i++) begin : g
    assign u_o[i].valid = h.valid & (sel == i);
    assign u_o[i].op = h.op;
    assign u_o[i].addr = h.addr + i;
    assign u_o[i].data = (i == 2) ? 8'bx : h.data ^ i;
  end
endmodule
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  tl_t h;
  tl_t uo [4];
  reg [7:0] sel = 0, cnt = 1;
  reg [7:0] r0, r1, r2;
  sock #(.N(4)) s (.h(h), .sel(sel), .u_o(uo));
  always_comb h = '{valid: cnt[0], op: cnt[3:1], addr: cnt, data: cnt << 1};
  wire [7:0] m = uo[sel[1:0]].data ^ uo[0].addr;
  always @(posedge clk) begin
    cnt <= cnt + 8'd3;
    sel <= sel + 8'd1;
    r0 <= m;
    r1 <= uo[1].data + uo[3].addr;
    r2 <= {7'b0, uo[0].valid};
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t m=%b r0=%b r1=%b r2=%b", $time, m, r0, r1, r2);
    end
    $finish;
  end
endmodule
