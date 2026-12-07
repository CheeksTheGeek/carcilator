// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USBCLASS testbench around the open-source class functions of WangXuan95/FPGA-USB-Device (full-speed USB device cores behind raw D+ / D-
// pins; pinned commit ebf0696f, LGPL-2.1, never committed, compiled from $OSS/fpga_usb_device): the pin-level full-speed host of
// crates/usb (`usb::pins`) + the class host driver and class checker (usb_class_fs_host of crates/usbclass-carc) <-> the core.
//   FUNC 1 usb_serial_top (CDC-ACM)   2 usb_serial2_top (two CDC-ACM)   3 usb_camera_top (UVC)   4 usb_disk_top (MSC)
//        5 usb_keyboard_top (HID)     6 usb_audio_top (UAC1 speaker + microphone)
// The testbench makes the user side of each function (a loopback FIFO, a pixel source, a RAM disk, a key generator, a sample source) and the
// D+ / D- nets: the host drives them through oe / dp_o / dn_o, the device through its tri-state outputs, the 1.5 kOhm pull-up of the device
// (usb_dp_pull) and the 15 kOhm pull-downs of the host are weak drivers.
//   +UC_SEED=n   +UC_FLAGS=n   +UC_HFAULT=n   +UC_QUIET
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 20000000;
  parameter int FUNC = 1;
  localparam int HALF = 8333;           // 60 MHz

  logic clk = 1'b0;
  always #(HALF) clk = ~clk;
  logic rstn = 1'b0;
  initial begin
    repeat (16) @(posedge clk);
    rstn <= 1'b1;
  end

  // ---- the line: strong drivers are the host (oe) and the device core; the pull-up / pull-downs are weak
  wire usb_dp, usb_dn, usb_dp_pull, usb_rstn;
  wire oe, dp_o, dn_o;
  assign usb_dp = oe ? dp_o : 1'bz;
  assign usb_dn = oe ? dn_o : 1'bz;
  assign (weak1, weak0) usb_dp = usb_dp_pull;
  assign (weak1, weak0) usb_dn = 1'b0;

  usb_class_fs_host #(.ADDR(5), .SEED(1), .CLASS(FUNC == 1 || FUNC == 2 ? 1 : FUNC == 3 ? 9 : FUNC == 4 ? 2 : FUNC == 5 ? 3 : 6)) host (
    .clk(clk), .reset(!rstn), .dp_i(usb_dp), .dn_i(usb_dn), .oe(oe), .dp_o(dp_o), .dn_o(dn_o));

  // ---- the user side
  generate
    if (FUNC == 1) begin : g_serial
      wire [7:0] recv_data; wire recv_valid; wire send_ready;
      reg [7:0] q [0:1023];
      reg [10:0] wp = 11'd0, rp = 11'd0;
      wire send_valid = (wp != rp);
      wire [7:0] send_data = q[rp[9:0]];
      always @(posedge clk) begin
        if (recv_valid) begin q[wp[9:0]] <= recv_data; wp <= wp + 11'd1; end
        if (send_valid && send_ready) rp <= rp + 11'd1;
      end
      usb_serial_top dut (.rstn(rstn), .clk(clk), .usb_dp_pull(usb_dp_pull), .usb_dp(usb_dp), .usb_dn(usb_dn), .usb_rstn(usb_rstn),
        .recv_data(recv_data), .recv_valid(recv_valid), .send_data(send_data), .send_valid(send_valid), .send_ready(send_ready),
        .debug_en(), .debug_data(), .debug_uart_tx());
    end
    if (FUNC == 2) begin : g_serial2
      wire [7:0] recv1_data, recv2_data; wire recv1_valid, recv2_valid, send1_ready, send2_ready;
      reg [7:0] q1 [0:1023];
      reg [7:0] q2 [0:1023];
      reg [10:0] wp1 = 11'd0, rp1 = 11'd0, wp2 = 11'd0, rp2 = 11'd0;
      wire send1_valid = (wp1 != rp1);
      wire send2_valid = (wp2 != rp2);
      wire [7:0] send1_data = q1[rp1[9:0]];
      wire [7:0] send2_data = q2[rp2[9:0]];
      always @(posedge clk) begin
        if (recv1_valid) begin q1[wp1[9:0]] <= recv1_data; wp1 <= wp1 + 11'd1; end
        if (send1_valid && send1_ready) rp1 <= rp1 + 11'd1;
        if (recv2_valid) begin q2[wp2[9:0]] <= recv2_data; wp2 <= wp2 + 11'd1; end
        if (send2_valid && send2_ready) rp2 <= rp2 + 11'd1;
      end
      usb_serial2_top dut (.rstn(rstn), .clk(clk), .usb_dp_pull(usb_dp_pull), .usb_dp(usb_dp), .usb_dn(usb_dn), .usb_rstn(usb_rstn),
        .recv1_data(recv1_data), .recv1_valid(recv1_valid), .send1_data(send1_data), .send1_valid(send1_valid), .send1_ready(send1_ready),
        .recv2_data(recv2_data), .recv2_valid(recv2_valid), .send2_data(send2_data), .send2_valid(send2_valid), .send2_ready(send2_ready),
        .debug_en(), .debug_data(), .debug_uart_tx());
    end
    if (FUNC == 3) begin : g_camera
      // the frame source: the pixel at byte i of frame n is (3 i + 17 n) mod 256, the pattern the UVC host driver checks
      wire vf_sof, vf_req;
      reg [31:0] fno = 32'hFFFFFFFF, pos = 32'd0;
      wire [31:0] pix = pos * 32'd3 + fno * 32'd17;
      reg [7:0] vf_byte = 8'd0;
      always @(posedge clk) begin
        if (vf_sof) begin fno <= fno + 32'd1; pos <= 32'd0; end
        else if (vf_req) begin pos <= pos + 32'd1; end
        // the core takes vf_byte in every clock until the next request (usb_camera_top.v: in_data <= vf_byte): the byte of a request
        // appears in the cycle after vf_req and stays until the next one
        if (vf_req) vf_byte <= pix[7:0];
      end
      usb_camera_top #(.FRAME_TYPE("YUY2"), .FRAME_W(14'd320), .FRAME_H(14'd240)) dut (.rstn(rstn), .clk(clk), .usb_dp_pull(usb_dp_pull),
        .usb_dp(usb_dp), .usb_dn(usb_dn), .usb_rstn(usb_rstn), .vf_sof(vf_sof), .vf_req(vf_req), .vf_byte(vf_byte),
        .debug_en(), .debug_data(), .debug_uart_tx());
    end
    if (FUNC == 4) begin : g_disk
      localparam int BLOCKS = 256;
      wire [40:0] mem_addr; wire mem_wen; wire [7:0] mem_wdata;
      reg [7:0] mem_rdata = 8'd0;
      reg [7:0] disk [0:BLOCKS*512-1];
      integer k;
      initial for (k = 0; k < BLOCKS * 512; k = k + 1) disk[k] = 8'd0;
      always @(posedge clk) begin
        mem_rdata <= disk[mem_addr[16:0]];
        if (mem_wen) disk[mem_addr[16:0]] <= mem_wdata;
      end
      usb_disk_top #(.BLOCK_COUNT(BLOCKS)) dut (.rstn(rstn), .clk(clk), .usb_dp_pull(usb_dp_pull), .usb_dp(usb_dp), .usb_dn(usb_dn),
        .usb_rstn(usb_rstn), .mem_addr(mem_addr), .mem_wen(mem_wen), .mem_wdata(mem_wdata), .mem_rdata(mem_rdata),
        .debug_en(), .debug_data(), .debug_uart_tx());
    end
    if (FUNC == 5) begin : g_keyboard
      // a key press every 20000 clocks once the device is connected
      reg [15:0] key_value = 16'h0400;
      reg key_request = 1'b0;
      reg [31:0] kc = 32'd0;
      always @(posedge clk) begin
        key_request <= 1'b0;
        if (!usb_rstn) kc <= 32'd0;
        else begin
          kc <= kc + 32'd1;
          if (kc == 32'd20000) begin
            kc <= 32'd0; key_request <= 1'b1; key_value <= key_value + 16'h0100;
          end
        end
      end
      usb_keyboard_top dut (.rstn(rstn), .clk(clk), .usb_dp_pull(usb_dp_pull), .usb_dp(usb_dp), .usb_dn(usb_dn), .usb_rstn(usb_rstn),
        .key_value(key_value), .key_request(key_request), .debug_en(), .debug_data(), .debug_uart_tx());
    end
    if (FUNC == 6) begin : g_audio
      wire audio_en; wire [15:0] audio_lo, audio_ro;
      reg [15:0] audio_li = 16'd0, audio_ri = 16'd0;
      reg [15:0] sc = 16'd0;
      always @(posedge clk) if (audio_en) begin sc <= sc + 16'd1; audio_li <= sc; audio_ri <= ~sc; end
      usb_audio_top dut (.rstn(rstn), .clk(clk), .usb_dp_pull(usb_dp_pull), .usb_dp(usb_dp), .usb_dn(usb_dn), .usb_rstn(usb_rstn),
        .audio_en(audio_en), .audio_lo(audio_lo), .audio_ro(audio_ro), .audio_li(audio_li), .audio_ri(audio_ri),
        .debug_en(), .debug_data(), .debug_uart_tx());
    end
  endgenerate

  initial begin
    #(WATCH_US * 1000000);
    $display("UCLS E2E FAIL: watchdog (%0d us) without the host program ending", WATCH_US);
    $finish;
  end
endmodule
