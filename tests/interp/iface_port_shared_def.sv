// Two instances of one wrapper definition, each connected to different interface instances, whose
// children forward the wrapper's interface ports: every instance must write its own interfaces.
interface ifc;
  integer value;
endinterface

module wrapper (
    ifc isuba,
    ifc isubb,
    input integer i_valuea,
    input integer i_valueb
);
  lower subsuba (.isub(isuba), .i_value(i_valuea));
  lower subsubb (.isub(isubb), .i_value(i_valueb));
endmodule

module lower (
    ifc isub,
    input integer i_value
);
  always @* isub.value = i_value;
endmodule

module t;
  ifc itop1a ();
  ifc itop1b ();
  ifc itop2a ();
  ifc itop2b ();
  wrapper c1 (.isuba(itop1a), .isubb(itop1b), .i_valuea(14), .i_valueb(15));
  wrapper c2 (.isuba(itop2a), .isubb(itop2b), .i_valuea(24), .i_valueb(25));
  initial begin
    #1;
    $display("%0d %0d %0d %0d", itop1a.value, itop1b.value, itop2a.value, itop2b.value);
    $finish;
  end
endmodule
