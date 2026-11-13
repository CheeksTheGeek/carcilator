`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  wire n5, n6, n7;
  assign (highz1, strong0) n5 = 1'b1;   // 1 with highz1: drives nothing -> z
  assign (strong1, highz0) n6 = 1'b0;   // 0 with highz0: drives nothing -> z
  assign (highz1, strong0) n7 = 1'b0;   // 0 is a strong0 drive
  wire [3:0] nv;
  assign (highz1, strong0) nv = 4'b1010;   // ones are highz1: z; zeros strong0
  wire ng; buf (highz1, strong0) gb1 (ng, 1'b1);
  wire ng0; buf (highz1, strong0) gb0 (ng0, 1'b0);
  wire m, m2;
  assign (highz1, strong0) m = 1'b1;
  assign (weak1, weak0) m = 1'b0;          // the weak0 driver is the only one driving
  assign (highz1, strong0) m2 = 1'b1;
  assign (weak1, weak0) m2 = 1'b1;
  initial begin
    #1;
    `CHK("28.11.highz-vector-per-bit", nv === 4'bz0z0)
    `CHK("28.11.highz-gate-drive", ng === 1'bz && ng0 === 1'b0)
    `CHK("28.11.highz-leaves-weak-driver", m === 1'b0 && m2 === 1'b1)
    `CHK("28.11.highz1-drives-z", n5 === 1'bz)
    `CHK("28.11.highz0-drives-z", n6 === 1'bz)
    `CHK("28.11.highz1-strong0-zero", n7 === 1'b0)
    $finish;
  end
endmodule
