// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: hdl-util/hdmi (src/hdmi.sv, an open HDMI 1.4a transmitter: video, audio sample / clock regeneration packets, AVI / SPD / audio
// InfoFrames) as the source of our HDMI link sink (hdmi_link_sink, crates/hdmi-carc: TMDS character decoder, frame / audio comparison, the HDMI
// link rule checker). The design disables its own serializer under `VERILATOR` (which Carcilator defines, like Verilator); the character stream is
// taken where the design's own Verilator bench takes it (the `tmds_internal` characters, 10 bits per channel per pixel clock, hierarchical read).
// Stimulus: every pixel is hdmi::source::default_pixel(x, y, frame) (rgb = {R, G, B}) registered from (cx, cy) as the design's README prescribes,
// every audio sample hdmi::source::default_sample(i) on a 48 kHz clk_audio. The sink compares pixels and audio bit-exactly.
// DVI=1 turns the data islands and guard bands off (DVI_OUTPUT), MODE = 2 then selects the DVI link checker.
// Output: the sink's "HDMI E2E PASS|FAIL" and "HDMI RULES [..] ids" lines.
`timescale 1ps/1ps

module tb;
  parameter int DVI = 0;
  parameter int MODE = 1;            // link checker: 1 HDMI sink, 2 DVI sink
  parameter int FRAMES = 3;
  parameter int FS = 48000;
  parameter longint WATCH_US = 200000;

  // one 126 MHz clock (x5), the pixel clock is x5 / 5 (both edges: 5 half periods high, 5 low), 25.2 MHz within 60 ppm
  logic clk_x5 = 1'b0;
  always #3968 clk_x5 = ~clk_x5;
  logic clk_pixel = 1'b0;
  integer half = 0;
  always @(clk_x5) begin
    half <= (half == 9) ? 0 : half + 1;
    clk_pixel <= (half < 5);
  end
  logic clk_audio = 1'b1;   // starts high: the first edge is the falling one that presents sample 0
  always #10416667 clk_audio = ~clk_audio;   // 48 kHz
  logic reset = 1'b1;
  initial begin
    repeat (20) @(posedge clk_pixel);
    reset <= 1'b0;
  end

  wire [9:0] cx, cy;
  logic [23:0] rgb = 24'd0;
  logic [23:0] aw [1:0];
  wire [2:0] tmds; wire tmds_clock;
  wire [9:0] fw, fh, sw, sh;
  // the stream starts in the last line of the frame before frame 0 (the design's START_Y), so the sink sees a clean frame boundary; the sink starts a pixel clock after reset
  hdmi #(.VIDEO_ID_CODE(1), .DVI_OUTPUT(DVI), .VIDEO_REFRESH_RATE(60), .AUDIO_RATE(FS), .AUDIO_BIT_WIDTH(24), .START_Y(524)) dut (
    .clk_pixel_x5(clk_x5), .clk_pixel(clk_pixel), .clk_audio(clk_audio), .reset(reset), .rgb(rgb), .audio_sample_word(aw),
    .tmds(tmds), .tmds_clock(tmds_clock), .cx(cx), .cy(cy), .frame_width(fw), .frame_height(fh), .screen_width(sw), .screen_height(sh));

  // hdmi::source::default_pixel(x, y, frame) masked to 8 bits, B = ch0, G = ch1, R = ch2
  integer frame = -1;   // incremented at the end of line 524 (the first line of the run), so line 0 is frame 0
  function automatic [23:0] pix(input integer x, input integer y, input integer f);
    logic [31:0] b, g, r;
    b = (32'(x) * 7) ^ (32'(y) * 13) ^ 32'(f);
    g = 32'(x) + 32'(y) * 5 + 32'(f) * 3;
    r = 32'(x) ^ (32'(y) << 3) ^ (32'(f) << 5);
    pix = {r[7:0], g[7:0], b[7:0]};
  endfunction
  // the pixel at (cx, cy) of this clock is sent in the next one (design README): rgb is registered from the counters
  always @(posedge clk_pixel) begin
    rgb <= pix(cx, cy, frame);
    if (!reset && cx == fw - 1 && cy == fh - 1) frame <= frame + 1;
  end
  // audio words default_sample(i): the sample for clk_audio edge i is presented on the falling edge before it (the design samples audio_sample_word at the
  // rising edge): left = (i * 0x9E37 ^ 0x123456) & 0xFFFFFF, right = (i * 0x51ED ^ 0xABCDEF) & 0xFFFFFF
  longint ai = 0;
  initial begin aw[0] = 24'd0; aw[1] = 24'd0; end
  always @(negedge clk_audio) begin
    if (!reset) begin
      aw[0] <= 24'((ai * 64'h9E37) ^ 64'h123456);
      aw[1] <= 24'((ai * 64'h51ED) ^ 64'hABCDEF);
      ai <= ai + 1;
    end
  end

  // the character stream: three 10-bit characters per pixel clock, the sink is clocked by the pixel clock
  wire [9:0] ch0 = dut.tmds_internal[0], ch1 = dut.tmds_internal[1], ch2 = dut.tmds_internal[2];
  // the sink starts SINK_DELAY pixel clocks after the reset is released: the design's reset state drives a video guard band (video_guard resets to 1) that is not
  // preceded by a preamble (a finding of its own, run with +SINK_AT_RESET to judge it); +SINK_DELAY=<n> overrides the default of 6
  integer sink_delay = 6;
  initial begin
    if ($test$plusargs("SINK_AT_RESET")) sink_delay = 0;
    if ($value$plusargs("SINK_DELAY=%d", sink_delay)) begin end
  end
  logic run = 1'b0;
  integer since_reset = 0;
  always @(negedge clk_pixel) begin
    if (reset) since_reset <= 0;
    else begin
      since_reset <= since_reset + 1;
      if (since_reset >= sink_delay) run <= 1'b1;
    end
  end
  wire sink_clk = clk_pixel & run;
  wire [31:0] viol, frames; wire hdmi_mode;
  hdmi_link_sink #(.MODE(MODE), .HACT(640), .HFP(16), .HSW(96), .HBP(48), .VACT(480), .VFP(10), .VSW(2), .VBP(33), .FRAMES(FRAMES),
                   .TMDS_HZ(25200000), .FS(DVI ? 0 : FS), .NOM_N(6144), .AVI_REQ(DVI ? 0 : 1), .EXPECT_VIC(DVI ? -1 : 1), .PIXELS(1), .WAKE_PS(0))
    sink (.tmds_clk(sink_clk), .epoch(4'd0), .ch0(ch0), .ch1(ch1), .ch2(ch2), .viol(viol), .frames(frames), .hdmi_mode(hdmi_mode));

  initial begin
    #(WATCH_US * 64'd1000000);
    $display("HDMI E2E FAIL: watchdog frames=%0d viol=%0d", frames, viol);
    $finish;
  end
endmodule
