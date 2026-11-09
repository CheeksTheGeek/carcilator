module t;
  reg [7:0] v = 8'hA5; reg [11:0] w = 12'h0x5; reg [7:0] xz = 8'bxz01_x10z; integer i = -42; real r = 3.14159; string s = "hi";
  reg [15:0] z16 = 16'hzzzz; reg [15:0] x16 = 16'hxxxx; reg [8:0] p = 9'b1_0000_0001; 
  reg signed [7:0] sv = -8'sd5; bit b1 = 1;
  initial begin
    $display("d:%d|%0d|%5d|%-5d", 12, 12, 12, 12);
    $display("d-neg:%d|%0d|%d", i, i, sv);
    $display("b:%b|%0b", v, v);
    $display("o:%o|%0o", v, v);
    $display("h:%h|%0h|%x", v, v, v);
    
    $display("h-xz:%h|%b", xz, xz);
    $display("d-x:%d|%0d|%d|%0d", x16, x16, z16, z16);
    $display("d-partial:%d|%0d", 8'b1x10, 8'b1x10);
    $display("h-allz:%h", z16);
    $display("c:%c|%c", 65, "B");
    $display("s:%s|%0s|%6s|%-6s|", "abc", "abc", "abc", "abc");
    $display("s-str:%s|%0s", s, s);
    $display("s-vec:%s|", 24'h414243);
    $display("f:%f|%0f|%8.3f|%.2f|%-8.1f|", r, r, r, r, r);
    $display("e:%e|%.2e", r, r);
    $display("g:%g|%g", r, 1.0e10);
    $display("pct:%%|%0d%%", 5);
    $display("esc:a\tb\\c\"d\101");
    $display("m:%m");
    
    
    
    
    
    $display("h-partial-x:%h", w);
    $display("l:%l");
    $display("p:%p", s);
    $display("v:%v", b1);
    $display("d-width-wide:%d", 64'd5);
    $display("d-width-12:%d", 12'd5);
    $display("b-nine:%b|%h|%o|%d", p, p, p, p);
    
    $displayb(8'd5, " ", 4'd3);
    $displayo(8'd9, " ", 4'd3);
    $displayh(8'd255, " ", 4'd3);
    $write("w1"); $write("w2\n");
    $writeb(8'd5); $write("\n");
    
    $display("str-concat:%s", {"ab", "cd"});
    
    $display("hier:%s", "end");
    $finish;
  end
endmodule
