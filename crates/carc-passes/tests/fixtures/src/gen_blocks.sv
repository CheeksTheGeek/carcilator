// generate blocks, named and unnamed begin blocks, block-local variables
module leaf #(parameter int N = 2, parameter bit INV = 0) (input logic [N-1:0] d, output logic [N-1:0] q);
  if (INV) begin : g_inv
    assign q = ~d;
  end else begin : g_pass
    assign q = d;
  end
endmodule
module gen_blocks (input logic clk, input logic [3:0] a, output logic [3:0] y, output logic [3:0] z);
  logic [3:0] r;
  for (genvar i = 0; i < 4; i++) begin : g_bit
    logic t;
    assign t = a[i] ^ a[(i + 1) % 4];
    assign y[i] = t;
  end
  leaf #(.N(4), .INV(1)) u_inv (.d(a), .q(z));
  leaf #(.N(4)) u_pass (.d(a), .q());
  always_ff @(posedge clk) begin : seq_blk
    logic [3:0] tmp;
    tmp = a + 4'd1;
    begin
      logic [3:0] inner;
      inner = tmp << 1;
      r <= inner;
    end
  end
  always_comb begin
    logic [1:0] cnt;
    cnt = 0;
    for (int k = 0; k < 4; k++) begin : cnt_loop
      if (a[k]) cnt = cnt + 1;
    end
    r[1:0] = cnt;
  end
  function automatic logic [3:0] swz(input logic [3:0] v);
    begin : fb
      logic [3:0] s;
      s = {v[0], v[1], v[2], v[3]};
      return s;
    end
  endfunction
  logic [3:0] sw;
  assign sw = swz(a);
endmodule
