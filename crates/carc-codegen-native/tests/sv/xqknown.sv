// Case ranges and powers over operands that are known at run time (lane v9-opx): the typed four-state body computes them
// in machine words, and an X or Z in any operand is never a range match and a power of an X operand is X
// (LRM 11.4.3, 12.5.4 inside ranges, 11.4.4).
module tb;
  reg [2:0] f3;
  reg signed [3:0] sv;
  reg [7:0] base;
  reg [3:0] e;
  integer ie;
  integer i;
  reg [7:0] y, z, c;
  reg [31:0] p, q, acc;
  reg signed [15:0] sp;

  always @* begin
    y = 8'h00;
    case (f3) inside
      [3'd1 : 3'd3]: y = 8'h11;
      [3'd6 : 3'd7]: y = 8'h22;
      default: y = 8'hee;
    endcase
    z = 8'h00;
    case (sv) inside
      [-4'sd3 : 4'sd2]: z = 8'h33;
      default: z = 8'h44;
    endcase
  end

  always @* begin
    p = base ** e;
    q = 32'd2 ** ie;
    sp = 16'sd3 ** e;
    acc = 0;
    for (i = 0; i < 4; i = i + 1) acc = acc + (2 ** i) - 1 + (e ** i);
    c = 8'd0;
    if ((base ** 3) > 8'd100) c = 8'd1;
  end

  task show(input [8*6-1:0] tag);
    begin
      #1 $display("%0s f3=%b sv=%b base=%b e=%b ie=%0d | y=%h z=%h p=%h q=%h sp=%h acc=%h c=%h", tag, f3, sv, base, e, ie, y, z, p, q, sp, acc, c);
    end
  endtask

  integer k;
  initial begin
    f3 = 0; sv = 0; base = 2; e = 0; ie = 0;
    show("start ");
    for (k = 0; k < 8; k = k + 1) begin f3 = k; sv = k - 4; base = k * 3; e = k; ie = k - 2; show("known "); end
    f3 = 3'bx01; show("f3 x  ");
    f3 = 3'b0z1; show("f3 z  ");
    f3 = 3'd2; sv = 4'bx000; show("sv x  ");
    sv = 4'sd2; base = 8'bx; e = 3; show("base x");
    base = 8'd5; e = 4'bz; show("e z   ");
    e = 4'd2; ie = 32'bx; show("ie x  ");
    ie = -1; show("ie -1 ");
    base = 0; e = 0; show("0**0  ");
    base = 0; ie = -3; show("0**-3 ");
    ie = 31; show("ie 31 ");
    ie = 32; show("ie 32 ");
    $finish;
  end
endmodule
