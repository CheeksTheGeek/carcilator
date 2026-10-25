module table_case(input logic [4:0] a, input logic [1:0] s, output logic [7:0] o1, output logic [7:0] o2, output logic [3:0] o3);
  always_comb begin
    case (a)
      5'd0: begin o1 = 8'h11; o2 = 8'h80; o3 = 4'h1; end
      5'd1: begin o1 = 8'h22; o2 = 8'h40; o3 = 4'h2; end
      5'd2: begin o1 = 8'h33; o2 = 8'h20; o3 = 4'h4; end
      5'd3: begin o1 = 8'h44; o2 = 8'h10; o3 = 4'h8; end
      5'd4: begin o1 = 8'h55; o2 = 8'h08; o3 = 4'h3; end
      5'd5: begin o1 = 8'h66; o2 = 8'h04; o3 = 4'h6; end
      5'd6: begin o1 = 8'h77; o2 = 8'h02; o3 = 4'hc; end
      5'd7: begin o1 = 8'h88; o2 = 8'h01; o3 = 4'h9; end
      5'd8: begin o1 = 8'h99; o2 = 8'hff; o3 = 4'h5; end
      5'd9: begin o1 = 8'haa; o2 = 8'h7f; o3 = 4'ha; end
      5'd10: begin o1 = 8'hbb; o2 = 8'h3f; o3 = 4'h7; end
      5'd11: begin o1 = 8'hcc; o2 = 8'h1f; o3 = 4'he; end
      5'd12: begin o1 = 8'hdd; o2 = 8'h0f; o3 = 4'hb; end
      5'd13: begin o1 = 8'hee; o2 = 8'h07; o3 = 4'hd; end
      5'd14: begin o1 = 8'hff; o2 = 8'h03; o3 = 4'hf; end
      default: begin o1 = {3'b0, a}; o2 = {s, a[3:0], 2'b01}; o3 = a[3:0] ^ {s, s}; end
    endcase
  end
endmodule
