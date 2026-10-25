// case statements that lower to lookup tables, enum completeness, overlap, sequential decoders
module case_tbl (input logic clk, input logic [3:0] sel, input logic [1:0] k, output logic [3:0] p, output logic [7:0] q, output logic [2:0] r, output logic [3:0] s);
  typedef enum logic [1:0] {E0, E1, E2, E3} e_t;
  e_t e;
  assign e = e_t'(k);
  // multi-LHS decoder with pre-default assignments
  always_comb begin
    p = 4'd1;
    q = 8'd9;
    case (sel)
      4'd0: begin p = 4'd2; q = 8'd3; end
      4'd1: begin p = 4'd4; q = 8'd5; end
      4'd2, 4'd3: begin p = 4'd6; q = 8'd7; end
      4'd4: p = 4'd8;
      default: ;
    endcase
  end
  // single-LHS table with default, sequential assignment
  always_ff @(posedge clk) begin
    case (k)
      2'd0: r <= 3'd1;
      2'd1: r <= 3'd2;
      2'd2: r <= 3'd3;
      default: r <= 3'd4;
    endcase
  end
  // unique case over an enum, fully covered
  always_comb begin
    unique case (e)
      E0: s = 4'd1;
      E1: s = 4'd2;
      E2: s = 4'd3;
      E3: s = 4'd4;
    endcase
  end
endmodule
