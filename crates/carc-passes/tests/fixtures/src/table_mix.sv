// V3Table: output assigned only on some paths, and a second always with a delayed assignment
/* verilator lint_off LATCH */
/* verilator lint_off MULTIDRIVEN */
/* verilator lint_off COMBDLY */
/* verilator lint_off WIDTHTRUNC */
/* verilator lint_off WIDTHEXPAND */
module table_mix(input logic [3:0] a, input logic [1:0] s, output logic [7:0] p, output logic [7:0] q, output logic [7:0] r);
  always @(*) begin
    p = {s, a} ^ 8'h5a;
    if (a[0] ^ s[1]) q = {a, a} + 8'h11;
    case (a[3:1])
      3'd0: q = 8'h01;
      3'd1: q = 8'h13;
      3'd2: q = 8'h27;
      3'd3: begin q = 8'h4f; p = 8'hff; end
      default: ;
    endcase
  end
  always @(a or s) begin
    r <= ({a, s} << 1) + {6'd0, s} + {4'd0, a} + 8'h33;
    if (a[3]) r <= {a, 4'h9} - {s, a, 2'b01};
  end
endmodule
