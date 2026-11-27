`timescale 1ns/1ps
module dbg2;
  integer n = 0;
  always @(tb.dut.builder_refresher_state or tb.dut.builder_refresher_next_state or tb.dut.builder_multiplexer_state or
           tb.dut.builder_multiplexer_next_state or tb.dut.main_cmd_ready or tb.dut.main_cmd_valid or tb.dut.main_cmd_last or
           tb.dut.main_sequencer_start0 or tb.dut.main_sequencer_done0 or tb.dut.main_wants_refresh)
    if ($realtime > 9100.0 && n < 80) begin
      n = n + 1;
      $display("[%0t] rstate=%0d->%0d mstate=%0d->%0d cmd_valid=%b cmd_ready=%b cmd_last=%b seq_start=%b seq_done=%b wants=%b",
        $time, tb.dut.builder_refresher_state, tb.dut.builder_refresher_next_state, tb.dut.builder_multiplexer_state,
        tb.dut.builder_multiplexer_next_state, tb.dut.main_cmd_valid, tb.dut.main_cmd_ready, tb.dut.main_cmd_last,
        tb.dut.main_sequencer_start0, tb.dut.main_sequencer_done0, tb.dut.main_wants_refresh);
    end
endmodule
