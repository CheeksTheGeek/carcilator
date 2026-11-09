// LRM 9.4.2 Table 9-2 (edge detection from x/z), 12.4 (if with an unknown condition in clocked code), 9.4.2.3 (iff),
// 9.4.3 (wait), 9.4.1 (unknown delay), 23.3.3.2/23.3.3.3 (unconnected ports). One PASS/FAIL line per rule.
module edge_probe #(parameter string ID = "", parameter logic F = 1'b0, parameter logic T = 1'b1,
                    parameter int PE = 0, parameter int NE = 0, parameter int CH = 0);
  logic s = F;
  int pe = 0, ne = 0, ch = 0;
  always @(posedge s) pe++;
  always @(negedge s) ne++;
  always @(s) ch++;
  initial begin
    #1 s = T;
    #1;
    if (pe == PE && ne == NE && ch == CH) $display("PASS %s", ID); else $display("FAIL %s pe=%0d ne=%0d ch=%0d", ID, pe, ne, ch);
  end
endmodule

module unconn_child (input logic a, input var logic b, input var bit c, input var int d, output logic ya, output logic yb, output logic yc, output logic yd);
  assign ya = (a === 1'bz);
  assign yb = (b === 1'bx);
  assign yc = (c === 1'b0);
  assign yd = (d === 0);
endmodule

module xprop_edges;

  // Table 9-2
  edge_probe #(.ID("edge-0-to-1"), .F(1'b0), .T(1'b1), .PE(1), .NE(0), .CH(1)) e01();
  edge_probe #(.ID("edge-0-to-x"), .F(1'b0), .T(1'bx), .PE(1), .NE(0), .CH(1)) e0x();
  edge_probe #(.ID("edge-0-to-z"), .F(1'b0), .T(1'bz), .PE(1), .NE(0), .CH(1)) e0z();
  edge_probe #(.ID("edge-x-to-1"), .F(1'bx), .T(1'b1), .PE(1), .NE(0), .CH(1)) ex1();
  edge_probe #(.ID("edge-z-to-1"), .F(1'bz), .T(1'b1), .PE(1), .NE(0), .CH(1)) ez1();
  edge_probe #(.ID("edge-1-to-0"), .F(1'b1), .T(1'b0), .PE(0), .NE(1), .CH(1)) e10();
  edge_probe #(.ID("edge-1-to-x"), .F(1'b1), .T(1'bx), .PE(0), .NE(1), .CH(1)) e1x();
  edge_probe #(.ID("edge-1-to-z"), .F(1'b1), .T(1'bz), .PE(0), .NE(1), .CH(1)) e1z();
  edge_probe #(.ID("edge-x-to-0"), .F(1'bx), .T(1'b0), .PE(0), .NE(1), .CH(1)) ex0();
  edge_probe #(.ID("edge-z-to-0"), .F(1'bz), .T(1'b0), .PE(0), .NE(1), .CH(1)) ez0();
  edge_probe #(.ID("edge-x-to-z-none"), .F(1'bx), .T(1'bz), .PE(0), .NE(0), .CH(1)) exz();
  edge_probe #(.ID("edge-z-to-x-none"), .F(1'bz), .T(1'bx), .PE(0), .NE(0), .CH(1)) ezx();
  edge_probe #(.ID("edge-0-to-0-none"), .F(1'b0), .T(1'b0), .PE(0), .NE(0), .CH(0)) e00();
  edge_probe #(.ID("edge-x-to-x-none"), .F(1'bx), .T(1'bx), .PE(0), .NE(0), .CH(0)) exx();

  // 12.4: an unknown `if` condition takes the else branch; a clocked flop therefore keeps capturing data
  logic clk = 0, rst = 1'bx, rst_n = 1, d = 1, q1 = 0, q2 = 0, q3 = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) if (rst) q1 <= 1'b0; else q1 <= d;
  always_ff @(posedge clk or negedge rst_n) if (!rst_n) q2 <= 1'b0; else q2 <= d;
  always_ff @(posedge clk or negedge rst_n) q3 <= !rst_n ? 1'b0 : d;   // ?: with an x condition merges: x vs d
  initial begin
    #12;                                                   // after the posedge at 5 and 15? (clk rises at 5, 15, 25 ...)
    #4 rst_n = 1'bx;                                       // t=16: 1 -> x is a negedge; !x is x, so the else branch runs
    #10;                                                   // posedge at 25 captures d as well
    if (q1 === 1'b1) $display("PASS ff-if-x-else"); else $display("FAIL ff-if-x-else");
    if (q2 === 1'b1) $display("PASS ff-async-reset-x-else"); else $display("FAIL ff-async-reset-x-else");
    if (q3 === 1'bx) $display("PASS ff-cond-x-merge"); else $display("FAIL ff-cond-x-merge");
    rst_n = 1'b0; #1;
    if (q2 === 1'b0) $display("PASS ff-async-reset-x-to-0"); else $display("FAIL ff-async-reset-x-to-0");
  end

  // 9.4.2.3 iff: an unknown guard does not enable the event
  logic g = 1'bx, ck2 = 0; int hits = 0;
  always @(posedge ck2 iff g) hits++;
  initial begin #1 ck2 = 1; #1 ck2 = 0; #1 if (hits == 0) $display("PASS iff-x-guard"); else $display("FAIL iff-x-guard hits=%0d", hits); end

  // 9.4.3 wait: an unknown condition does not release the process
  logic wx = 1'bx; int waited = 0;
  initial begin wait (wx); waited = 1; end
  initial begin #3 if (waited == 0) $display("PASS wait-x-blocks"); else $display("FAIL wait-x-blocks"); end

  // 9.4.1 an unknown delay is zero
  logic [3:0] dly = 4'bx; time t0, t1;
  initial begin t0 = $time; #(dly); t1 = $time; if (t1 === t0) $display("PASS delay-x-is-zero"); else $display("FAIL delay-x-is-zero"); end

  // 23.3.3.2 / 23.3.3.3 unconnected input ports
  logic ya, yb, yc, yd;
  unconn_child u (.a(), .b(), .c(), .d(), .ya(ya), .yb(yb), .yc(yc), .yd(yd));
  initial begin #1;
    if (ya === 1'b1) $display("PASS unconnected-net-input-is-z"); else $display("FAIL unconnected-net-input-is-z");
    if (yb === 1'b1) $display("PASS unconnected-var-logic-input-is-x"); else $display("FAIL unconnected-var-logic-input-is-x");
    if (yc === 1'b1) $display("PASS unconnected-var-bit-input-is-0"); else $display("FAIL unconnected-var-bit-input-is-0");
    if (yd === 1'b1) $display("PASS unconnected-var-int-input-is-0"); else $display("FAIL unconnected-var-int-input-is-0");
  end

  // 6.8 initial values
  logic i1; reg [2:0] i2; integer i3; int i4; bit i5; time i6; logic [3:0] i7 [1:0];
  initial begin #1;
    if (i1 === 1'bx && i2 === 3'bxxx && i3 === 'x && i6 === 'x) $display("PASS init-4state-x"); else $display("FAIL init-4state-x");
    if (i4 === 0 && i5 === 1'b0) $display("PASS init-2state-0"); else $display("FAIL init-2state-0");
    if (i7[0] === 4'bxxxx && i7[1] === 4'bxxxx) $display("PASS init-array-x"); else $display("FAIL init-array-x");
  end

  // 11.5.1 unpacked array: unknown / out-of-range index reads x for a 4-state element, a write is ignored
  logic [3:0] arr [3:0]; integer ix = 'x, ioob = 9;
  initial begin
    arr[0] = 1; arr[1] = 2; arr[2] = 3; arr[3] = 4; #1;
    if (arr[ix] === 4'bxxxx) $display("PASS array-x-index-read"); else $display("FAIL array-x-index-read");
    if (arr[ioob] === 4'bxxxx) $display("PASS array-oob-read"); else $display("FAIL array-oob-read");
    arr[ix] = 4'd9; arr[ioob] = 4'd9;
    if (arr[0] === 4'd1 && arr[1] === 4'd2 && arr[2] === 4'd3 && arr[3] === 4'd4) $display("PASS array-x-index-write-ignored"); else $display("FAIL array-x-index-write-ignored");
  end

  // 11.4.11 conditional operator on nets (continuous assignment)
  logic cn = 1'bx; logic [3:0] na = 4'b1010, nb = 4'b1x00; wire [3:0] nw = cn ? na : nb;
  initial begin #1; if (nw === 4'b1xx0) $display("PASS net-cond-x-merge"); else $display("FAIL net-cond-x-merge"); end

  // 6.5/28.12: resolution of multiple drivers
  logic d1 = 1'b1, d0 = 1'b0, dz = 1'bz; wire w10 = d1; assign w10 = d0; wire wz1 = dz; assign wz1 = d1; wire wzz = dz; assign wzz = dz;
  initial begin #1;
    if (w10 === 1'bx) $display("PASS wire-1-0-conflict-x"); else $display("FAIL wire-1-0-conflict-x");
    if (wz1 === 1'b1) $display("PASS wire-z-1-is-1"); else $display("FAIL wire-z-1-is-1");
    if (wzz === 1'bz) $display("PASS wire-z-z-is-z"); else $display("FAIL wire-z-z-is-z");
  end

  // 21.2.1.2 display of x and z
  logic [3:0] hx = 4'bxxxx, hz = 4'bzzzz, hm = 4'b1x00, hzm = 4'b1z00, hxz = 4'bxz00;
  initial begin #1;
    if ($sformatf("%h|%h|%h|%h|%h", hx, hz, hm, hzm, hxz) == "x|z|X|Z|X") $display("PASS display-hex-x-z"); else $display("FAIL display-hex-x-z %s", $sformatf("%h|%h|%h|%h|%h", hx, hz, hm, hzm, hxz));
    if ($sformatf("%b|%d|%o", hm, hx, hm) == "1x00| x|1X") $display("PASS display-b-d-o"); else $display("FAIL display-b-d-o %s", $sformatf("%b|%d|%o", hm, hx, hm));
  end
  initial #40 $finish;
endmodule
