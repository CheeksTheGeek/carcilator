`include "chk.svh"
//@rule 6.3.2.1-general
module r_6_3_2_1_general;
  trireg (small) s; trireg (medium) m; trireg (large) l;
  reg en, d;
  assign s = en ? d : 1'bz; assign m = en ? d : 1'bz; assign l = en ? d : 1'bz;
  initial begin
    en = 1; d = 1; #1; en = 0; #1;
    `CHK("6.3.2.1-general", s === 1'b1 && m === 1'b1 && l === 1'b1)
  end
endmodule
//@rule 6.3.2.2-general
module r_6_3_2_2_general;
  wire a, b, c, e;
  assign (strong1, weak0) a = 1'b1;  assign (weak1, strong0) a = 1'b0;
  assign (supply0, strong1) b = 1'b0; assign (strong0, strong1) b = 1'b1;
  assign (highz1, strong0) c = 1'b1;
  assign (pull1, weak0) e = 1'b1; assign (weak1, weak0) e = 1'b0;
  initial begin #1 `CHK("6.3.2.2-general", a === 1'bx && b === 1'b0 && c === 1'bz && e === 1'b1) end
endmodule
//@rule 6.6.4.1-general
module r_6_6_4_1_general;
  trireg (large) a; trireg (small) b; reg ea, eb, da, db, c;
  assign a = ea ? da : 1'bz; assign b = eb ? db : 1'bz;
  tranif1 (a, b, c);
  initial begin
    c = 0; ea = 1; eb = 1; da = 1; db = 0; #1;
    ea = 0; eb = 0; #1;
    c = 1; #1;
    `CHK("6.6.4.1-general", a === 1'b1 && b === 1'b1)
  end
endmodule
//@rule 6.6.4.2-general
module r_6_6_4_2_general;
  trireg #(0,0,5) t; reg en, d; bit v0, v1;
  assign t = en ? d : 1'bz;
  initial begin
    en = 1; d = 1; #1; en = 0; #3; v0 = (t === 1'b1); #3; v1 = (t === 1'bx);
    `CHK("6.6.4.2-general", v0 && v1)
  end
endmodule
//@rule 6.19.5.7-general
module r_6_19_5_7_general;
  typedef enum {RED, GREEN, BLUE} color_t;
  color_t c; int n = 0; string s = "";
  initial begin
    c = c.first;
    forever begin
      n++; s = {s, c.name};
      if (c == c.last) break;
      c = c.next;
    end
    `CHK("6.19.5.7-general", n == 3 && s == "REDGREENBLUE" && c.num == 3 && c.prev == GREEN)
  end
endmodule
