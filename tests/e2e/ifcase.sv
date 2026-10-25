module tb;
  logic [3:0] sel;
  logic [7:0] r;
  initial begin
    sel = 4'd2;
    case (sel)
      4'd0: r = 8'h11;
      4'd1, 4'd2: r = 8'h22;
      default: r = 8'hff;
    endcase
    if (r == 8'h22) $display("hit %h", r); else $display("miss %h", r);
    $write("no newline");
    $display("");
    $finish;
  end
endmodule
