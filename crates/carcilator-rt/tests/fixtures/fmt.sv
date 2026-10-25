// Format-conversion fixture. One $display per line; the Rust test table in
// tests/fmt.rs lists the same cases in the same order. Goldens: fmt.out
// (captured from Verilator 5.032: verilator --binary -Wno-fatal --timing --public-flat-rw -O0 --top t, so $display is evaluated at run time, not constant folded).
`timescale 1ns/1ps
module t;
  logic [7:0] a = 8'hA5;
  logic [7:0] five = 8'd5;
  logic [15:0] b = 16'h000f;
  logic [31:0] x = 32'hdeadbeef;
  logic [99:0] w = 100'h1_2345_6789_abcd_ef01_2345_6789;
  logic [63:0] q = 64'hffff_ffff_ffff_ffff;
  logic signed [7:0] s = -8'sd5;
  logic signed [69:0] sw = -70'sd123456789012345678901;
  logic [3:0] n4 = 4'b0101;
  real r = 3.14159;
  string str = "hello";
  initial begin
    $display("%d", a);                       // 0
    $display("%d", five);                    // 1
    $display("%0d", five);                   // 2
    $display("%5d", a);                      // 3
    $display("%-5d|", a);                    // 4
    $display("%05d", a);                     // 5
    $display("%h", x);                       // 6
    $display("%h", five);                    // 7
    $display("%0h", b);                      // 8
    $display("%x", w);                       // 9
    $display("%0x", w);                      // 10
    $display("%o", a);                       // 11
    $display("%b", a);                       // 12
    $display("%0b", a);                      // 13
    $display("%b", n4);                      // 14
    $display("%s", str);                     // 15
    $display("%10s|", str);                  // 16
    $display("%-10s|", str);                 // 17
    $display("%c", 8'd65);                   // 18
    $display("%d", s);                       // 19
    $display("%0d", s);                      // 20
    $display("%d", w);                       // 21
    $display("%d", sw);                      // 22
    $display("%0d", q);                      // 23
    $display("%e", r);                       // 24
    $display("%f", r);                       // 25
    $display("%g", r);                       // 26
    $display("%8.3f|", r);                   // 27
    $display("%-10.2e|", r);                 // 28
    $display("%0.0f", r);                    // 29
    $display("%f", a);                       // 30
    $display("%d", r);                       // 31
    $display("%%|%d", five);                 // 32
    $display("%m");                          // 33
    $display("%v", n4);                      // 34
    $display("%-5d|%5d|", a, a);             // 35
    $display("%4h|%-6b|", five, n4);        // 36
    $display("%s", a);                       // 37
    $display("x=%d y=%h", a, x);            // 38
    $display("%t", $time);                   // 39  time 0
    #10;
    $display("%t", $time);                   // 40
    $display("%0t|", $time);                 // 41
    $display("%12t|", $time);                // 42
    $display("%-12t|", $time);               // 43
    $display("%t", $realtime);               // 44
    $timeformat(-9, 2, " ns", 10);
    $display("%t", $time);                   // 45
    $display("%t|", $realtime);              // 46
    $timeformat(-12, 0, "", 8);
    $display("%t", $time);                   // 47
    $timeformat(-6, 3, "us", 0);
    $display("%t", $time);                   // 48
    $display("%0t", $realtime);              // 49
    $finish;
  end
endmodule
