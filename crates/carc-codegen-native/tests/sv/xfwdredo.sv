// Lane v9-fwdredo: the redo analysis of a multi-step cluster (`redoable`, stat.rs) reads the analysis' read sets (`var_set(&unit.reads)`), which name
// the forwarded wire `b = a[7:4]` and not the source `a` the emitted code reads. A multi-step cluster holds the forwarded selects, their readers
// (comb gates in several steps, reading the wire alone, the wire and the source, and a chain through a second wire), and later steps that
// consume the results; X only in the forwarded bits makes the fast body bail to the four-state body, which re-runs the steps from the start.
// (A later step that writes a bit of `a` itself cannot exist: the scheduler orders every writer of a variable before every reader of it and puts
// anything else in a loop step, which the redo analysis rejects. See docs/spikes/v9-fwdredo.md.)
module xfwdredo;
  reg clk = 0;
  always #5 clk = !clk;
  reg [7:0] n = 0;
  logic [31:0] a = 32'h0;                       // a reg: never-written bits keep X
  logic [3:0] b;  assign b = a[7:4];            // selection forward
  logic [3:0] b2; assign b2 = a[27:24];         // second forward of the same source
  logic [3:0] r;  assign r = b + 4'h2;          // reader of the wire alone
  logic [3:0] q;  assign q = b ^ a[23:20];      // reader of the wire and the source
  logic [3:0] c;  assign c = b2;                // whole copy of a forwarded wire (chain)
  logic [7:0] z;  assign z = {q, r} + 8'h1;     // later steps consuming the results
  logic [7:0] y;  assign y = z ^ {c, c};
  logic [7:0] w;  assign w = y + {r, q};
  // two-state twin
  bit [31:0] a2 = 32'h0;
  bit [3:0] tb;  assign tb = a2[7:4];
  bit [3:0] tb2; assign tb2 = a2[27:24];
  bit [3:0] tr;  assign tr = tb + 4'h2;
  bit [3:0] tq;  assign tq = tb ^ a2[23:20];
  bit [3:0] tc;  assign tc = tb2;
  bit [7:0] tz;  assign tz = {tq, tr} + 8'h1;
  bit [7:0] ty;  assign ty = tz ^ {tc, tc};
  bit [7:0] tw;  assign tw = ty + {tr, tq};
  int unk = 0;
  reg [31:0] chk = 0;
  reg [31:0] chk2 = 0;
  always @(posedge clk) begin
    n <= n + 1;
    case (n % 3)
      0: a[7:4] <= a[7:4] + 4'h3;
      1: a[23:20] <= a[23:20] + 4'h5;
      default: a[27:24] <= a[27:24] + 4'h7;
    endcase
    if (n == 7) a[7:4] <= 4'bx01z;
    if (n == 8) a[7:4] <= 4'h6;
    if (n == 14) a[27:24] <= 4'b1xx0;
    if (n == 15) a[27:24] <= 4'h2;
    if (n == 20) a[23:20] <= 4'bxxxx;
    if (n == 21) a[23:20] <= 4'h9;
    case (n % 3)
      0: a2[7:4] <= a2[7:4] + 4'h3;
      1: a2[23:20] <= a2[23:20] + 4'h5;
      default: a2[27:24] <= a2[27:24] + 4'h7;
    endcase
    if ($isunknown(w)) unk <= unk + 1;
    chk <= {chk[23:0], w} ^ {24'b0, c, r};
    chk2 <= {chk2[23:0], tw} ^ {24'b0, tc, tr};
  end
  initial begin
    #400;
    $display("unk=%0d chk=%h chk2=%h w=%h tw=%h", unk, chk, chk2, w, tw);
    $finish;
  end
endmodule
