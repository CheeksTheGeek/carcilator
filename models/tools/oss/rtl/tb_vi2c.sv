// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: alexforencich/verilog-i2c (rtl/i2c_master.v: an I2C controller with AXI-Stream command and data ports) as the controller of our
// 24C02 EEPROM target model (periph_i2c_tgt KIND 1: 256 bytes, 8-byte pages, write cycle time TWC) with the UM10204 bus checker
// (periph_i2c_mon, Fast-mode). The driver is a command sequencer: page write, ACK polling (address-only writes until the target acknowledges),
// random-address read back (pointer write + repeated start + one read), sequential read of a page, a second page and a cross-page write
// that wraps inside the page. Every byte read is compared with what the model must hold.
// Output: "I2C: PASS (<n> bytes checked, <m> polls)" / "I2C: FAIL ...", then "I2C viol <n>".
`timescale 1ps/1ps

module tb;
  parameter int PRESCALE = 63;        // 100 MHz / (4 * 63) = 397 kHz (the design's formula prescale = Fclk / (4 * Fscl) for 400 kHz); +PRESCALE=<n> overrides
  parameter longint TWC_PS = 200000000;
  parameter longint WATCH_US = 200000;

  logic [15:0] prescale = 16'(PRESCALE);
  integer psv;
  initial if ($value$plusargs("PRESCALE=%d", psv)) prescale = 16'(psv);

  logic clk = 1'b0;
  always #5000 clk = ~clk;
  logic rst = 1'b1;
  initial #200000 rst = 1'b0;

  logic [6:0] c_addr; logic c_start = 0, c_read = 0, c_write = 0, c_wmult = 0, c_stop = 0, c_valid = 0; wire c_ready;
  wire [7:0] d_data; wire d_valid, d_last; wire d_ready;
  wire [7:0] r_data; wire r_valid, r_last; logic r_ready = 1'b1;
  wire scl_o, scl_t, sda_o, sda_t, busy, bus_control, bus_active, missed_ack;
  wire t_scl_lo, t_sda_lo;
  wire scl = ~(t_scl_lo | (~scl_t & ~scl_o));
  wire sda = ~(t_sda_lo | (~sda_t & ~sda_o));
  wire [31:0] viol;

  i2c_master dut (
    .clk(clk), .rst(rst), .s_axis_cmd_address(c_addr), .s_axis_cmd_start(c_start), .s_axis_cmd_read(c_read), .s_axis_cmd_write(c_write),
    .s_axis_cmd_write_multiple(c_wmult), .s_axis_cmd_stop(c_stop), .s_axis_cmd_valid(c_valid), .s_axis_cmd_ready(c_ready),
    .s_axis_data_tdata(d_data), .s_axis_data_tvalid(d_valid), .s_axis_data_tready(d_ready), .s_axis_data_tlast(d_last),
    .m_axis_data_tdata(r_data), .m_axis_data_tvalid(r_valid), .m_axis_data_tready(r_ready), .m_axis_data_tlast(r_last),
    .scl_i(scl), .scl_o(scl_o), .scl_t(scl_t), .sda_i(sda), .sda_o(sda_o), .sda_t(sda_t),
    .busy(busy), .bus_control(bus_control), .bus_active(bus_active), .missed_ack(missed_ack), .prescale(prescale), .stop_on_idle(1'b0));

  periph_i2c_tgt #(.KIND(1), .ADDR(8'h50), .GC(0), .STRETCH_PS(0), .SDA_DELAY_PS(0), .TWC_PS(TWC_PS), .WAKE_PS(10000))
    tgt (.wake(clk), .scl(scl), .sda(sda), .scl_lo(t_scl_lo), .sda_lo(t_sda_lo));
  periph_i2c_mon #(.MODE(1), .HS(0), .WAKE_PS(10000)) mon (.wake(clk), .scl(scl), .sda(sda), .viol(viol));

  // received bytes
  logic [7:0] rx [0:63];
  integer nrx = 0;
  always @(posedge clk) if (r_valid && r_ready) begin rx[nrx] <= r_data; nrx <= nrx + 1; end
  integer nmiss = 0;
  always @(posedge clk) if (missed_ack) nmiss <= nmiss + 1;

  task automatic issue(input [6:0] a, input st, input rd, input wr, input wm, input sp);
    @(posedge clk); #1;
    c_addr = a; c_start = st; c_read = rd; c_write = wr; c_wmult = wm; c_stop = sp; c_valid = 1;
    @(posedge clk); while (!c_ready) @(posedge clk);
    #1; c_valid = 0;
  endtask
  // data stream: a queue of bytes offered to the master as it asks for them; bytes it never takes (an address that was not acknowledged) are flushed
  logic [7:0] dq [0:63]; logic dql [0:63];
  integer dq_rd = 0, dq_wr = 0;
  logic flush = 1'b0;
  assign d_valid = (dq_rd != dq_wr);
  assign d_data = dq[dq_rd % 64];
  assign d_last = dql[dq_rd % 64];
  always @(posedge clk) begin
    if (flush) dq_rd <= dq_wr;
    else if (d_valid && d_ready) dq_rd <= dq_rd + 1;
  end
  task automatic push(input [7:0] b, input last);
    dq[dq_wr % 64] = b; dql[dq_wr % 64] = last; dq_wr = dq_wr + 1;
  endtask
  task automatic flush_data;
    @(posedge clk); #1; flush = 1; @(posedge clk); #1; flush = 0;
  endtask
  // +GAP_NS=<n>: idle time the bench leaves after each transaction (the core itself keeps no bus free time: finding I2C-T10)
  integer gap_ns = 0;
  initial if ($value$plusargs("GAP_NS=%d", gap_ns)) begin end
  task automatic wait_idle;
    repeat (4) @(posedge clk);
    while (busy) @(posedge clk);
    repeat (4) @(posedge clk);
    #(64'(gap_ns) * 1000);
  endtask

  integer errors = 0, checked = 0, polls = 0;
  logic [7:0] mem [0:255];   // what the EEPROM must hold

  function automatic [7:0] pat(input integer a, input integer salt);
    pat = 8'((a * 37) ^ (salt * 91) ^ 8'h5a);
  endfunction

  // page write: pointer byte then n data bytes in one write_multiple transaction with a stop
  task automatic page_write(input [7:0] ptr, input integer n, input integer salt);
    push(ptr, 0);
    for (int i = 0; i < n; i++) push(pat(ptr + i, salt), i == n - 1);
    issue(7'h50, 1, 0, 0, 1, 1);
    wait_idle;
    flush_data;
    // the model's page wraps inside the 8-byte page
    for (int i = 0; i < n; i++) mem[{ptr[7:3], 3'((ptr[2:0] + i) % 8)}] = pat(ptr + i, salt);
  endtask
  // ACK polling: address + write + pointer byte until the target acknowledges its address
  task automatic ack_poll(input [7:0] ptr);
    integer miss0, tries;
    tries = 0;
    forever begin
      miss0 = nmiss;
      push(ptr, 1);
      issue(7'h50, 1, 0, 1, 0, 1);
      wait_idle;
      flush_data;
      polls++;
      tries++;
      if (nmiss == miss0) break;
      if (tries > 2000) begin errors++; $display("I2C: FAIL ACK polling never succeeded"); break; end
    end
  endtask
  // random read: pointer write (no stop), repeated start + one read with stop
  task automatic read_one(input [7:0] a);
    integer n0;
    n0 = nrx;
    push(a, 1);
    issue(7'h50, 1, 0, 1, 0, 0);
    issue(7'h50, 1, 1, 0, 0, 1);
    wait_idle;
    if (nrx != n0 + 1) begin errors++; $display("I2C: FAIL read %0d returned %0d bytes", a, nrx - n0); end
    else begin
      checked++;
      if (rx[n0] !== mem[a]) begin errors++; $display("I2C: FAIL byte %0d read %h want %h", a, rx[n0], mem[a]); end
    end
  endtask
  // sequential read of n bytes from a
  task automatic read_seq(input [7:0] a, input integer n);
    integer n0;
    n0 = nrx;
    push(a, 1);
    issue(7'h50, 1, 0, 1, 0, 0);
    for (int i = 0; i < n; i++) issue(7'h50, i == 0, 1, 0, 0, i == n - 1);
    wait_idle;
    if (nrx != n0 + n) begin errors++; $display("I2C: FAIL sequential read %0d returned %0d of %0d bytes", a, nrx - n0, n); end
    else for (int i = 0; i < n; i++) begin
      checked++;
      if (rx[n0 + i] !== mem[(a + i) & 8'hff]) begin errors++; $display("I2C: FAIL seq byte %0d read %h want %h", (a + i) & 255, rx[n0 + i], mem[(a + i) & 8'hff]); end
    end
  endtask

  initial begin
    for (int i = 0; i < 256; i++) mem[i] = 8'hff;   // erased
    c_addr = 0;
    wait (!rst);
    repeat (100) @(posedge clk);
    page_write(8'h00, 8, 1);
    ack_poll(8'h00);
    read_seq(8'h00, 8);
    page_write(8'h40, 8, 2);
    ack_poll(8'h40);
    read_one(8'h43);
    read_one(8'h02);
    read_seq(8'h38, 16);                   // across an erased and a written region
    page_write(8'h5c, 8, 3);               // starts mid-page: the pointer wraps inside the page
    ack_poll(8'h5c);
    read_seq(8'h58, 12);
    page_write(8'hf8, 4, 4);
    ack_poll(8'hf8);
    read_seq(8'hf8, 8);
    repeat (50) @(posedge clk);
    #5000000;
    if (errors == 0) $display("I2C: PASS (%0d bytes checked, %0d polls, %0d missed acks)", checked, polls, nmiss);
    else $display("I2C: FAIL (%0d errors)", errors);
    $display("I2C viol %0d", viol);
    $finish;
  end
  initial begin
    #(WATCH_US * 64'd1000000);
    $display("I2C: FAIL watchdog");
    $finish;
  end
endmodule
