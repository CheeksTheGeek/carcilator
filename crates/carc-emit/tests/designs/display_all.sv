// $display of every format specifier, width and padding variant.
module display_all;
  logic [7:0] b8 = 8'hA5;
  logic [15:0] b16 = 16'h1234;
  logic [31:0] b32 = 32'hdeadbeef;
  logic [63:0] b64 = 64'h0123456789abcdef;
  logic [95:0] b96 = 96'h1111_2222_3333_4444_5555_6666;
  logic signed [7:0] s8 = -8'sd5;
  logic signed [31:0] s32 = -32'sd123456;
  logic signed [63:0] s64 = -64'sd9876543210;
  logic [2:0] b3 = 3'b101;
  logic [0:0] b1 = 1'b1;
  real r = 3.14159265358979;
  real big = 12345678.9e5;
  string str = "hello";
  reg [8*5-1:0] vstr = "abcde";
  initial begin
    $display("plain text, no args");
    $display("d: %d|%0d|%5d|%-5d|%05d", b8, b8, b8, b8, b8);
    $display("sd: %d|%0d|%d|%0d", s8, s8, s32, s64);
    $display("h: %h|%0h|%x|%X|%H", b16, b16, b32, b32, b64);
    $display("h96: %h|%0h", b96, b96);
    $display("o: %o|%0o|%o", b8, b16, b64);
    $display("b: %b|%0b|%b|%8b", b3, b3, b8, b3);
    $display("c: %c%c%c", 8'd72, 8'd105, 8'd33);
    $display("s: %s|%0s|%10s|%-10s|", str, str, str, str);
    $display("vs: %s|%0s|%0d", vstr, vstr, vstr[7:0]);
    $display("f: %f|%0f|%8.3f|%-12.2f|%.0f", r, r, r, r, r);
    $display("e: %e|%0e|%.2e|%12.4e", r, r, r, big);
    $display("g: %g|%0g|%.3g|%g", r, r, r, big);
    $display("pct: 100%% done");
    $display("t: %t|%0t|%10t", $time, $time, $time);
    $display("m: %m");
    $display("mix: %0d %0h %0b %0o %s %0f", b8, b8, b8, b8, str, r);
    $display("zero pad: %03d %04h %08b", b8, b16, b8);
    $display("1bit: %b %d %h %o", b1, b1, b1, b1);
    $write("write no newline|");
    $write("second|%0d\n", 42);
    $display();
    $display("tail %0d", 7);
    #7;
    $display("after delay: %0t", $time);
    $finish;
  end
endmodule
