`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  real r; shortreal sr; reg [63:0] b64; reg [31:0] b32; int i;
  initial begin
    `CHK("20.5.itor", $itor(5) == 5.0)
    `CHK("20.5.itor-neg", $itor(-3) == -3.0)
    `CHK("20.5.rtoi-trunc", $rtoi(3.9) == 3)
    `CHK("20.5.rtoi-trunc-neg", $rtoi(-3.9) == -3)
    r = 1.5;
    b64 = $realtobits(r);
    `CHK("20.5.realtobits", b64 == 64'h3FF8000000000000)
    `CHK("20.5.bitstoreal", $bitstoreal(64'h4000000000000000) == 2.0)
    sr = 1.5;
    `CHK("20.5.shortrealtobits", $shortrealtobits(sr) == 32'h3FC00000)
    `CHK("20.5.bitstoshortreal", $bitstoshortreal(32'h40000000) == 2.0)
    `CHK("20.5.signed", $signed(4'b1111) == -1)
    `CHK("20.5.unsigned", $unsigned(-4'sd1) == 15)
    `CHK("20.5.signed-width", $bits($signed(4'b1111)) == 4)
    `CHK("20.5.rtoi-type-integer", $bits($rtoi(1.0)) == 32)
    i = $rtoi(2147483647.0);
    `CHK("20.5.rtoi-int-max", i == 2147483647)
    `CHK("20.5.bitstoreal-nan-roundtrip", $realtobits($bitstoreal(64'h7FF8000000000001)) == 64'h7FF8000000000001)
    `CHK("20.5.cast-real-round", int'(2.5) == 3 && int'(-2.5) == -3 && int'(2.4) == 2)
    $finish;
  end
endmodule
