// LRM 19.7.1: cross_retain_auto_bins (default 1) keeps automatic cross bins beside user bins; 0 removes them.
module t;
  bit [1:0] a, b;
  covergroup keep;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a23 = {[2:3]}; }
    cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { bins n = !binsof(ca.a0); }
  endgroup
  covergroup drop;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a23 = {[2:3]}; }
    cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { option.cross_retain_auto_bins = 0; bins n = !binsof(ca.a0); }
  endgroup
  keep k = new; drop d = new;
  initial begin
    a = 2; b = 1; k.sample(); d.sample();
    if (k.x.get_coverage() > 33.3 && k.x.get_coverage() < 33.4 && d.x.get_coverage() == 100.0) $display("PASS");
    else $display("FAIL %f %f", k.x.get_coverage(), d.x.get_coverage());
    $finish;
  end
endmodule
