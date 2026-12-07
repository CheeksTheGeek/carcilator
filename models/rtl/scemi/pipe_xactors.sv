// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Two SCE-MI pipe transactors around the crc_engine DUT (rtl/scemi/crc_engine.sv).
//
//  xactor_a: clocked pipes, deferred visibility (VISIBILITY_MODE 2), 4 words per receive. The request pipe carries a message
//            as a sequence of 32-bit elements with eom on the last one; the transactor reads up to 4 elements per receive
//            (a nozzle) and feeds the engine one word per clock. The response pipe carries {crc, len, sum} (3 elements, eom).
//            Both pipes use the blocking calls synchronised to the clock (sync_control 1).
//  xactor_b: unclocked pipes, immediate visibility with notification threshold 1 (a fifo, 5.8.5.2.3), one word per receive,
//            asynchronous blocking calls (the ok-to-receive / ok-to-send events of 5.8.5.4.1).
//
// Run-time fault hook of the example (a deliberate misuse of the HDL-side API, to show the checker's rules):
//   +SCEMI_XFAULT=1  xactor_b once calls try_receive with 3 elements on a pipe whose PAYLOAD_MAX_ELEMENTS is 2  (SCEMI-P-HDL-PAYLOAD)
//   +SCEMI_XFAULT=2  xactor_b receives with sync_control 1 on its unclocked pipe                                   (SCEMI-P-HDL-SYNC)
`timescale 1ps/1ps

module xactor_a (
  input logic clk,
  input logic rst
);
  scemi_input_pipe #(.BYTES_PER_ELEMENT(4), .PAYLOAD_MAX_ELEMENTS(4), .BUFFER_MAX_ELEMENTS(16), .VISIBILITY_MODE(2),
                     .IS_CLOCKED_INTF(1)) req (clk);
  scemi_output_pipe #(.BYTES_PER_ELEMENT(4), .PAYLOAD_MAX_ELEMENTS(4), .BUFFER_MAX_ELEMENTS(16), .VISIBILITY_MODE(2),
                      .IS_CLOCKED_INTF(1)) rsp (clk);

  logic        v, l;
  logic [31:0] d;
  wire         ov;
  wire  [31:0] ocrc, olen, osum;
  crc_engine dut (.clk(clk), .rst(rst), .in_valid(v), .in_data(d), .in_last(l), .out_valid(ov), .out_crc(ocrc), .out_len(olen),
                  .out_sum(osum));

  logic [127:0] words;
  int           nvalid;
  bit           eom;

  // request side: receive up to 4 words, feed the engine one per clock
  initial begin
    v = 0;
    l = 0;
    d = 0;
    wait (rst === 1'b0);
    forever begin
      req.receive(4, nvalid, words, eom);
      for (int i = 0; i < nvalid; i++) begin
        v <= 1'b1;
        d <= words[32*i +: 32];
        l <= eom && (i == nvalid - 1);
        @(posedge clk);
      end
      v <= 1'b0;
      l <= 1'b0;
    end
  end

  // response side: results queue in a ring, a sender drains it through the output pipe
  logic [95:0] ring [0:15];
  int wp = 0;
  int rp = 0;
  always @(posedge clk) begin
    if (ov) begin
      ring[wp % 16] <= {osum, olen, ocrc};
      wp <= wp + 1;
    end
  end
  initial begin
    forever begin
      @(posedge clk);
      if (rp != wp) begin
        rsp.send(3, {32'h0, ring[rp % 16]}, 1'b1);
        rp = rp + 1;
      end
    end
  end
endmodule

module xactor_b (
  input logic clk,
  input logic rst
);
  scemi_input_pipe #(4, 2, 8, 1, 1) reqb ();
  scemi_output_pipe #(4, 4, 8, 1, 1) rspb ();

  logic        v, l;
  logic [31:0] d;
  wire         ov;
  wire  [31:0] ocrc, olen, osum;
  crc_engine dut (.clk(clk), .rst(rst), .in_valid(v), .in_data(d), .in_last(l), .out_valid(ov), .out_crc(ocrc), .out_len(olen),
                  .out_sum(osum));

  logic [63:0] words;
  int          nvalid;
  bit          eom;
  int          xfault = 0;
  int          sc = 0;

  initial begin
    if ($value$plusargs("SCEMI_XFAULT=%d", xfault)) begin
      if (xfault == 2) sc = 1;
    end
  end

  // fault 1: one try_receive that asks for more elements than PAYLOAD_MAX_ELEMENTS
  initial begin
    bit [63:0] tmp;
    bit te;
    #200000;
    if (xfault == 1) void'(reqb.try_receive(0, 3, tmp, te));
  end

  initial begin
    v = 0;
    l = 0;
    d = 0;
    wait (rst === 1'b0);
    forever begin
      reqb.receive(1, nvalid, words, eom, sc);
      @(posedge clk);
      v <= 1'b1;
      d <= words[31:0];
      l <= eom;
      @(posedge clk);
      v <= 1'b0;
      l <= 1'b0;
    end
  end

  logic [95:0] ring [0:15];
  int wp = 0;
  int rp = 0;
  always @(posedge clk) begin
    if (ov) begin
      ring[wp % 16] <= {osum, olen, ocrc};
      wp <= wp + 1;
    end
  end
  initial begin
    forever begin
      @(posedge clk);
      if (rp != wp) begin
        rspb.send(3, {32'h0, ring[rp % 16]}, 1'b1);
        rp = rp + 1;
      end
    end
  end
endmodule
