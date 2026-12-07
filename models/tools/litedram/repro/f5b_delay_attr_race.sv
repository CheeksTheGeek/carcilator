// F5b probe: do ODELAYE3/IDELAYE3 latch their attributes the same way in iverilog and carcilator?
// DQS in LiteDRAM uses DELAY_FORMAT=TIME, DELAY_TYPE=VARIABLE, DELAY_VALUE=312 (ps), REFCLK 400 MHz, UPDATE_MODE=ASYNC.
// Prints the unisim's internal latched count, CNTVALUEOUT (EN_VTC=0) and the measured data delay.
`timescale 1ps/1ps
module tb;
  glbl glbl();
  reg clk = 0; always #1250 clk = ~clk;
  reg rst = 1, d = 0;
  wire o_out, i_out; wire [8:0] o_cnt, i_cnt;
  ODELAYE3 #(.CASCADE("NONE"), .DELAY_FORMAT("TIME"), .DELAY_TYPE("VARIABLE"), .DELAY_VALUE(312), .REFCLK_FREQUENCY(400.0),
             .SIM_DEVICE("ULTRASCALE_PLUS"), .UPDATE_MODE("ASYNC"), .IS_CLK_INVERTED(0), .IS_RST_INVERTED(0)) od
    (.CASC_IN(1'b0), .CASC_RETURN(1'b0), .CE(1'b0), .CLK(clk), .CNTVALUEIN(9'd0), .EN_VTC(1'b0), .INC(1'b1), .LOAD(1'b0),
     .ODATAIN(d), .RST(rst), .DATAOUT(o_out), .CNTVALUEOUT(o_cnt));
  IDELAYE3 #(.CASCADE("NONE"), .DELAY_FORMAT("TIME"), .DELAY_SRC("IDATAIN"), .DELAY_TYPE("VARIABLE"), .DELAY_VALUE(312),
             .REFCLK_FREQUENCY(400.0), .SIM_DEVICE("ULTRASCALE_PLUS"), .UPDATE_MODE("ASYNC"), .IS_CLK_INVERTED(0), .IS_RST_INVERTED(0)) id
    (.CASC_IN(1'b0), .CASC_RETURN(1'b0), .CE(1'b0), .CLK(clk), .CNTVALUEIN(9'd0), .DATAIN(1'b0), .EN_VTC(1'b0), .IDATAIN(d),
     .INC(1'b1), .LOAD(1'b0), .RST(rst), .DATAOUT(i_out), .CNTVALUEOUT(i_cnt));
  realtime t0, to, ti;
  initial begin
    #20000 rst = 0;
    #20000;
    $display("od.idelay_count_pre=%0d od.CNTVALUEOUT=%0d  id.idelay_count_pre=%0d id.CNTVALUEOUT=%0d", od.idelay_count_pre, o_cnt, id.idelay_count_pre, i_cnt);
    #5000 d = 1; t0 = $realtime;
    fork
      begin @(posedge o_out); to = $realtime - t0; end
      begin @(posedge i_out); ti = $realtime - t0; end
    join
    $display("measured delay: ODELAYE3 %0.1f ps, IDELAYE3 %0.1f ps (DELAY_VALUE 312)", to, ti);
    $finish;
  end
  initial begin #200000 $display("TIMEOUT"); $finish; end
endmodule
