module lf; initial $display("lf-base"); endmodule
module lf_alt; initial $display("lf-alt"); endmodule
module mid; lf a(); lf b(); endmodule
module top2; mid m1(); mid m2(); lf c(); endmodule
config inner;
  design work.mid;
  default liblist work;
  instance mid.b use work.lf_alt;
endconfig
config cfg_cell;
  design work.top2;
  default liblist work;
  cell lf use work.lf_alt;          // 33.4.1.3 cell clause: every lf becomes lf_alt
endconfig
config cfg_hier;
  design work.top2;
  default liblist work;
  instance top2.m2 use work.inner:config;   // hierarchical config 33.4.3
endconfig
module t; endmodule
