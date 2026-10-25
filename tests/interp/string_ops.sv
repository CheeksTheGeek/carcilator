// String operators, concatenation, replication, conversions and the string methods.
module t;
  string a, b, c;
  string s;
  byte ch;
  int i;
  bit [23:0] bits;
  real r;
  initial begin
    a = "hello";
    b = "world";
    $display("eq %b %b ne %b %b", a == b, a == "hello", a != b, a != "hello");
    $display("lt %b %b le %b ge %b gt %b", a < b, b < a, a <= "hello", a >= "hello", b > a);
    c = {a, " ", b};
    $display("concat [%s] len %0d", c, c.len());
    c = {3{a}};
    $display("repl [%s] %0d", c, c.len());
    bits = 24'h414243;
    s = string'(bits);
    $display("from bits [%s]", s);
    s = "Hello World";
    $display("upper [%s] lower [%s]", s.toupper(), s.tolower());
    $display("substr [%s]", s.substr(2, 5));
    $display("getc %0d %c", s.getc(1), s.getc(1));
    s.putc(0, "J");
    $display("putc [%s]", s);
    $display("compare %0d %0d %0d", a.compare(b), b.compare(a), a.compare(a));
    $display("icompare %0d", b.icompare("WORLD"));
    s = "123";
    i = s.atoi();
    $display("atoi %0d", i + 1);
    s = "ff";
    $display("atohex %0d", s.atohex());
    s = "17";
    $display("atooct %0d", s.atooct());
    s = "101";
    $display("atobin %0d", s.atobin());
    s = "3.5";
    r = s.atoreal();
    $display("atoreal %f", r);
    s.itoa(42);
    $display("itoa [%s]", s);
    s.hextoa(255);
    $display("hextoa [%s]", s);
    s.octtoa(8);
    $display("octtoa [%s]", s);
    s.bintoa(5);
    $display("bintoa [%s]", s);
    s.realtoa(1.5);
    $display("realtoa [%s]", s);
    s = (i > 3) ? "big" : "small";
    $display("tern [%s]", s);
    case (s)
      "big": $display("case big");
      "small": $display("case small");
      default: $display("case none");
    endcase
    s = "";
    $display("empty len %0d", s.len());
    $finish;
  end
endmodule
