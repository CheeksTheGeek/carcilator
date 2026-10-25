// A module without a `timescale runs in Verilator's default 1ps, so `5ns` is 5000 units
// (slang's own default unit is 1ns, which would make it 5).
module t;
  initial begin
    #5ns $write("[%0t] %0d\n", $time, $time);
    #1 $write("[%0t]\n", $time);
    #1.5ns $write("[%0t] %0d\n", $time, $time);
  end
endmodule
