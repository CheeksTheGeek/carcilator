// Kind 2 of docs/spikes/v8-settle.md: a latch whose enable is comb logic of a clock and a flop.
// At a rising edge the clock gate `g1 = clk & en_f` is evaluated in the Active region, before the
// NBA region commits `en_f`, so the latch is open for that instant whenever `en_f` was 1 and
// stores `d`; after the commit `en_f` is 0 and the latch is closed again. A schedule that
// evaluated comb logic only after the commit would never open it. Deterministic in every legal
// order (the NBA region starts only when the Active region is empty), so native must equal the
// interpreter, and the latch is static by the settle rule.
module t;
  reg clk = 0;
  reg en_f = 1;
  reg [7:0] d = 8'h10;
  reg [7:0] lat = 8'h00;
  wire g1 = clk & en_f;
  always_latch if (g1) lat = d;
  always #5 clk = ~clk;
  always @(posedge clk) en_f <= ~en_f;
  initial begin
    #7 d = 8'h21;
    #10 d = 8'h32;
    #10 d = 8'h43;
    #10 d = 8'h54;
    #10 d = 8'h65;
    #10 d = 8'h76;
  end
  initial begin
    #3 $display("t=%0t lat=%h", $time, lat);
    repeat (11) begin
      #5 $display("t=%0t lat=%h g1=%b", $time, lat, g1);
    end
    $finish;
  end
endmodule
