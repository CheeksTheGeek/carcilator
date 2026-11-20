// Interface instances, interface ports (plain and with a modport), and hierarchical references
// down into children and interfaces.
interface bus_if;
  logic [3:0] value;
  logic       valid;
  modport src(output value, output valid);
  modport snk(input value, input valid);
endinterface

module producer (bus_if.src b, input logic [3:0] seed);
  always_comb begin
    b.value = seed + 4'd1;
    b.valid = 1'b1;
  end
endmodule

module consumer (bus_if.snk b, output logic [4:0] sum);
  assign sum = {1'b0, b.value} + (b.valid ? 5'd10 : 5'd0);
endmodule

module pair (input logic [3:0] seed, output logic [4:0] sum);
  bus_if link ();
  producer p (.b(link), .seed(seed));
  consumer c (.b(link), .sum(sum));
endmodule

module top;
  logic [4:0] s1, s2;
  logic [3:0] seed1 = 4'd3, seed2 = 4'd8;
  pair u1 (.seed(seed1), .sum(s1));
  pair u2 (.seed(seed2), .sum(s2));
  initial begin
    #1 $display("s1=%0d s2=%0d link1=%0d link2=%0d", s1, s2, u1.link.value, u2.link.value);
    seed1 = 4'd9;
    #1 $display("s1=%0d s2=%0d valid=%b", s1, s2, u1.link.valid);
    u2.link.value = 4'd0;
    #1 $display("after poke: s2=%0d", s2);
    $finish;
  end
endmodule
