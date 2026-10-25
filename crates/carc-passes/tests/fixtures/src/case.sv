// case / casez / casex, defaults, pragmas, unique / priority
module case_t (input logic [2:0] sel, input logic [3:0] a, b, input logic [7:0] w, output logic [3:0] y1, y2, y3, y4, y5, y6, y7);
  always_comb begin
    case (sel)
      3'd0: y1 = a;
      3'd1: y1 = b;
      3'd2, 3'd3: y1 = a & b;
      default: y1 = 4'd0;
    endcase
  end
  always_comb begin
    casez (w)
      8'b1???_????: y2 = 4'd8;
      8'b01??_????: y2 = 4'd7;
      8'b001?_????: y2 = 4'd6;
      8'b0001_????: y2 = 4'd5;
      default: y2 = 4'd0;
    endcase
  end
  always_comb begin
    casex (w[3:0])
      4'b1xx1: y3 = 4'd1;
      4'b01x0: y3 = 4'd2;
      default: y3 = 4'd3;
    endcase
  end
  always_comb begin
    unique case (sel[1:0])
      2'd0: y4 = a;
      2'd1: y4 = b;
      2'd2: y4 = ~a;
      2'd3: y4 = ~b;
    endcase
  end
  always_comb begin
    priority case (1'b1)
      w[0]: y5 = 4'd1;
      w[1]: y5 = 4'd2;
      default: y5 = 4'd0;
    endcase
  end
  always_comb begin
    case (sel) // synopsys full_case parallel_case
      3'd0: y6 = a;
      3'd1: y6 = b;
      3'd2: y6 = a | b;
      3'd3: y6 = a ^ b;
      3'd4: y6 = ~a;
      3'd5: y6 = ~b;
      3'd6: y6 = 4'hf;
      3'd7: y6 = 4'h0;
    endcase
  end
  always_comb begin
    unique0 case (sel[0])
      1'b0: y7 = a;
      1'b1: y7 = b;
    endcase
  end
endmodule
