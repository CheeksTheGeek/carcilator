// Lane v9-winl: selection forwarding. Wires that are a part select, a bit select, a truncation, a zero extension and a
// concatenation of four-state variables (some bits X at the start and later) read by static comb and clocked units.
module xselfwd;
  reg clk = 0;
  always #5 clk = !clk;
  reg [15:0] a;          // starts X: the select copies must carry the X bits exactly
  reg [7:0] q = 8'h5a;
  reg [3:0] n = 0;
  wire [3:0] ps = a[7:4];            // part select
  wire bs = a[9];                    // bit select
  wire [3:0] tr = a[11:0];           // truncation (a 12-bit slice to 4 bits through a port-like assign)
  wire [11:0] ze = {4'b0, q};        // zero extension (the low byte is forwardable)
  wire [11:0] cc = {a[3:0], q};      // concatenation of two variables
  wire [3:0] hi = cc[11:8];          // select of a concatenation wire
  wire [3:0] g = a[3:0] & q[3:0];    // a gate: never forwarded
  reg [31:0] acc = 0;
  wire [7:0] mix = {ps, tr} ^ ze[7:0] ^ {bs, bs, bs, bs, hi};
  always @(posedge clk) begin
    n <= n + 1;
    acc <= acc * 3 + {20'b0, cc} + {28'b0, ps} + {31'b0, bs} + {24'b0, mix} + {28'b0, g} + {20'b0, ze};
    q <= q + 8'd7;
    if (n == 3) a[7:0] <= 8'hc3;
    if (n == 6) a[15:8] <= 8'h96;
    if (n == 9) a <= 16'hxx5a;
    if (n == 12) a <= 16'h1234;
  end
  wire [3:0] ob = a[5:2];            // read by the testbench below: stays stored
  reg [15:0] seen = 0;
  always @(negedge clk) seen <= {seen[11:0], ob} ^ {12'b0, tr};
  initial begin
    #300;
    $display("acc=%h seen=%h a=%b q=%h ob=%b", acc, seen, a, q, ob);
    $finish;
  end
endmodule
