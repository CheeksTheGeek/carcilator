// lane v9-xram: the read cone of a RAM macro (`Q <= 'x` on a write cycle, words nothing wrote are X) feeding a chain of
// combinational units whose other inputs (an address, selects) change every cycle. The chain is one cluster with a guarded
// slow sequence; its steps carry unit marks (a step runs only when an input of it, or an earlier step it reads, changed).
// Native must equal the interpreter through known, X and Z values, value-equal writes, writes that change only the unknown
// plane, and inputs that change while the RAM output stays put.
module tb;
  reg clk = 0;
  reg [4:0] n = 0;
  reg [3:0] adr = 0;
  reg [15:0] din = 16'h1234;
  reg we = 0, me = 1;
  reg [15:0] q;                // the RAM output register: X until the first read cycle, X again after a write
  reg [15:0] mem [0:15];       // words nothing wrote are X
  reg [3:0] sel = 0;
  reg [15:0] k = 16'h00ff;
  always @(posedge clk) begin
    if (me && we) begin mem[adr] <= din; q <= 'x; end
    if (me && !we) q <= mem[adr];
  end
  wire [15:0] c0 = q ^ {k[7:0], k[15:8]};
  wire [15:0] c1 = c0 + {12'd0, sel};
  wire [15:0] c2 = {c1[7:0], c0[15:8]} & ~{16{sel[0]}} | (c1 & {16{sel[0]}});
  wire [15:0] c3 = c2 | {k[3:0], c0[11:0]};
  wire [15:0] c4 = sel[1] ? c3 : c1;
  wire [15:0] c5 = {c4[3:0], c3[15:4]} ^ c2;
  wire [15:0] c6 = c5 - c4;
  wire        p0 = ^c6;
  wire [3:0]  p1 = c6[7:4] + c5[3:0];
  wire [15:0] c7 = k + {12'd0, adr};
  wire [15:0] c8 = c7 ^ {c7[7:0], c7[15:8]};
  reg [15:0] r6, r8; reg r0; reg [3:0] r1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 5'd1;
    adr <= adr + 4'd3;
    sel <= sel + 4'd1;
    din <= din + 16'h0101;
    we <= (n == 5'd2) || (n == 5'd3) || (n == 5'd9) || (n == 5'd20);
    if (n == 5'd6) k <= 16'h5a5a;
    if (n == 5'd7) k <= 16'h5a5a;             // an equal write
    if (n == 5'd12) k <= {k[15:8], 8'bx0x1_0z10};
    if (n == 5'd14) k <= 16'h0ff0;
    if (n == 5'd25) k <= 16'hxxxx;
    if (n == 5'd27) k <= 16'h1111;
    r6 <= c6; r8 <= c8; r0 <= p0; r1 <= p1;
  end
  initial begin
    repeat (40) begin
      #10 $display("t=%0t n=%0d adr=%0d we=%b q=%b c2=%b c4=%b c6=%b p0=%b p1=%b c8=%h | %b %h %b %b", $time, n, adr, we, q, c2, c4, c6, p0, p1, c8, r6, r8, r0, r1);
    end
    $finish;
  end
endmodule
