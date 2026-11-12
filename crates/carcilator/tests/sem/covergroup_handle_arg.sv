// A covergroup constructor argument that is not a number of at most 64 bits (a class handle, a
// wider vector) is read by the coverpoint at sample time. Lowering the sample wrote the 64-bit
// stored value into a local of the argument's type: "CIR verification failed: writes t10 into a
// place of type t0".
module t;
  class CS;
    bit test;
    bit enable;
  endclass

  class C;
    CS state;
    covergroup cg(CS st);
      cp: coverpoint st.test iff (st.enable) {
        bins zero = {0};
        bins one = {1};
      }
    endgroup
    function new();
      state = new;
      cg = new(state);
    endfunction
  endclass

  covergroup cg_wide(bit [95:0] w);
    cp: coverpoint w[80] {
      bins one = {1};
    }
  endgroup

  CS gs = new;
  covergroup cg_mod(CS st);
    cp: coverpoint st.test {
      bins zero = {0};
      bins one = {1};
    }
  endgroup
  cg_mod cm = new(gs);

  C c = new;
  bit [95:0] wv;
  cg_wide cw = new(wv);
  int errs = 0;
  initial begin
    // The embedded group, the group of the module, both reading a class handle argument.
    c.state.enable = 1;
    c.state.test = 1;
    c.cg.sample();
    if (c.cg.get_inst_coverage() != 50.0) begin
      errs++;
      $display("FAIL embedded %f", c.cg.get_inst_coverage());
    end
    gs.test = 0;
    cm.sample();
    gs.test = 1;
    cm.sample();
    if (cm.get_inst_coverage() != 100.0) begin
      errs++;
      $display("FAIL module %f", cm.get_inst_coverage());
    end
    // iff guard through the handle: disabled samples do not count.
    c.state.enable = 0;
    c.state.test = 0;
    c.cg.sample();
    if (c.cg.get_inst_coverage() != 50.0) begin
      errs++;
      $display("FAIL iff %f", c.cg.get_inst_coverage());
    end
    cw.sample();
    if (errs == 0) $display("PASS");
    $finish;
  end
endmodule
