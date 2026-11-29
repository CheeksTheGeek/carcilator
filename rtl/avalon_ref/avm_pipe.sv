// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// avm_pipe: a PIPELINED Avalon-MM agent memory (docs/ref/avalon): the counterpart of avm_mem, which serializes commands. 2**MEM_AW words of DATA_W bits,
// word addressed. Two modes:
//   RDV = 1 (readdatavalid): a command FIFO of ALLOWANCE + 4 beats decouples the interface from the memory. Commands are accepted while `waitrequest` is
//     LOW and, when ALLOWANCE > 0, for the first ALLOWANCE command cycles of a `waitrequest` run (waitrequestAllowance, AV 3.2 / 3.5); `waitrequest` is
//     raised when the FIFO has no more than ALLOWANCE free entries (so every allowed command fits) or at random (WAIT_PCT / 16). Commands leave the FIFO in
//     order, one per cycle: a write beat is applied to the memory, a read starts a burst that returns one word per cycle (random gaps, GAP_PCT / 16) through a
//     READ_LAT-stage delay line, so SEVERAL READS ARE OUTSTANDING at once and responses come back in command order. Data is read when the command leaves the
//     FIFO, so a read sees every write accepted before it and none accepted after it.
//   RDV = 0 (fixed read latency, no readdatavalid): a command is applied when it is accepted; the word read is presented exactly READ_LAT cycles after the
//     cycle the command was accepted (readLatency, AV 3.3 / 3.5.4.2). Single word reads only (BURST_W is ignored); no allowance.
// LINEWRAP = 1 (linewrapBursts, AV 3.5.5.3): a burst of n words (a power of two) wraps inside its n-word aligned line: the beat after the last word of the
// line is the first word of the line, so the requested word comes first. Write bursts are `burstcount` consecutive write beats; the Agent takes address and burstcount from the first beat. No writeresponsevalid / response.
//
// BUG: 4 LINEWRAP is ignored (the burst increments past the line: read-back scoreboard), 1 every read burst is followed by one more readdatavalid (the extra
// response lands on the next outstanding read, RD-2 ReadTooEarly, and the Host reports a response with no read outstanding), 2 a command accepted during a
// `waitrequest` run (the allowance path) loses its byteenable: every lane is written (read-back scoreboard), 3 fixed latency: data arrives one cycle late
// (scoreboard).
module avm_pipe #(
  parameter int DATA_W    = 32,
  parameter int ADDR_W    = 16,
  parameter int MEM_AW    = 10,
  parameter int BURST_W   = 6,
  parameter int ALLOWANCE = 0,
  parameter int RDV       = 1,
  parameter int READ_LAT  = 2,
  parameter int WAIT_PCT  = 4,
  parameter int GAP_PCT   = 3,
  parameter int LINEWRAP  = 0,
  parameter int BUG       = 0
) (
  input  logic                clk,
  input  logic                reset_n,
  input  logic [ADDR_W-1:0]   address,
  input  logic                read,
  input  logic                write,
  input  logic [DATA_W-1:0]   writedata,
  input  logic [DATA_W/8-1:0] byteenable,
  input  logic [BURST_W-1:0]  burstcount,
  output logic [DATA_W-1:0]   readdata,
  output logic                readdatavalid,
  output logic                waitrequest
);
  localparam int NB = DATA_W / 8;
  localparam int D  = ALLOWANCE + 4;

  logic [DATA_W-1:0] mem [0:(1<<MEM_AW)-1];
  initial for (int k = 0; k < (1<<MEM_AW); k++) mem[k] = '0;

  logic [15:0] lfsr;
  always_ff @(posedge clk) begin
    if (!reset_n) lfsr <= 16'hBEEF;
    else          lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
  end
  wire rnd_wait = (lfsr[3:0] < WAIT_PCT);
  wire rnd_gap  = (lfsr[7:4] < GAP_PCT);

  function automatic logic [DATA_W-1:0] merge(input logic [DATA_W-1:0] old, input logic [DATA_W-1:0] nw, input logic [NB-1:0] s);
    for (int l = 0; l < NB; l++) merge[8*l +: 8] = s[l] ? nw[8*l +: 8] : old[8*l +: 8];
  endfunction

  wire cmd = read || write;

  // the next word address of a burst of n words: incrementing, or wrapping inside the n-word line (LINEWRAP, n a power of two)
  function automatic logic [ADDR_W-1:0] wrap_next(input logic [ADDR_W-1:0] a, input logic [BURST_W-1:0] n);
    logic [ADDR_W-1:0] m;
    m = ADDR_W'(n) - ADDR_W'(1);
    if (LINEWRAP != 0 && BUG != 4 && n > 1) wrap_next = (a & ~m) | ((a + ADDR_W'(1)) & m);
    else                                    wrap_next = a + ADDR_W'(1);
  endfunction

  generate
    if (RDV != 0) begin : g_pipe
      // ---- command FIFO
      logic [ADDR_W-1:0]   f_addr [0:D-1];
      logic [DATA_W-1:0]   f_data [0:D-1];
      logic [NB-1:0]       f_be   [0:D-1];
      logic [BURST_W-1:0]  f_bc   [0:D-1];
      logic                f_rd   [0:D-1];
      int                  wp, rp, count, cmdrun;
      wire                 accept = cmd && (!waitrequest || (ALLOWANCE > 0 && cmdrun < ALLOWANCE));

      // ---- pop side
      logic                rd_busy;
      logic [ADDR_W-1:0]   rd_addr;
      logic [BURST_W-1:0]  rd_left;
      logic                dup;
      logic [BURST_W-1:0]  rd_n;
      logic [BURST_W-1:0]  w_n;
      logic [DATA_W-1:0]   last_data;
      logic [ADDR_W-1:0]   wbase;
      logic [BURST_W-1:0]  wleft;
      wire                 pop = (count > 0) && !rd_busy;
      wire [ADDR_W-1:0]    p_addr = f_addr[rp];
      wire [BURST_W-1:0]   p_bc   = (f_bc[rp] == '0) ? BURST_W'(1) : f_bc[rp];

      // ---- response delay line
      logic [DATA_W-1:0]   dl_data [0:READ_LAT-1];
      logic                dl_v    [0:READ_LAT-1];
      logic                issue;
      logic [DATA_W-1:0]   issue_data;
      assign issue = rd_busy && !rnd_gap && (rd_left != 0);
      assign issue_data = mem[rd_addr[MEM_AW-1:0]];

      wire [31:0] count_next = count + (accept ? 1 : 0) - (pop ? 1 : 0);
      wire        free_wait  = (D - int'(count_next)) <= ALLOWANCE;

      always_ff @(posedge clk) begin
        if (!reset_n) begin
          wp <= 0; rp <= 0; count <= 0; cmdrun <= 0; waitrequest <= 1'b1;
          rd_busy <= 1'b0; rd_addr <= '0; rd_left <= '0; dup <= 1'b0; rd_n <= '0; w_n <= '0; wbase <= '0; wleft <= '0;
          for (int k = 0; k < READ_LAT; k++) dl_v[k] <= 1'b0;
        end else begin
          cmdrun <= waitrequest ? (cmd ? cmdrun + 1 : cmdrun) : 0;
          waitrequest <= free_wait || rnd_wait;
          if (accept) begin
            f_addr[wp] <= address; f_data[wp] <= writedata; f_be[wp] <= (BUG == 2 && waitrequest) ? {NB{1'b1}} : byteenable; f_bc[wp] <= burstcount; f_rd[wp] <= read;
            wp <= (wp + 1) % D;
          end
          count <= int'(count_next);
          if (pop) begin
            rp <= (rp + 1) % D;
            if (f_rd[rp]) begin
              rd_busy <= 1'b1; rd_addr <= p_addr; rd_left <= p_bc; rd_n <= p_bc;
            end else begin
              if (wleft == '0) begin
                mem[p_addr[MEM_AW-1:0]] <= merge(mem[p_addr[MEM_AW-1:0]], f_data[rp], f_be[rp]);
                w_n <= p_bc; wbase <= wrap_next(p_addr, p_bc); wleft <= p_bc - 1'b1;
              end else begin
                mem[wbase[MEM_AW-1:0]] <= merge(mem[wbase[MEM_AW-1:0]], f_data[rp], f_be[rp]);
                wbase <= wrap_next(wbase, w_n); wleft <= wleft - 1'b1;
              end
            end
          end
          if (issue) begin
            rd_addr <= wrap_next(rd_addr, rd_n); rd_left <= rd_left - 1'b1;
            if (rd_left == 1) rd_busy <= 1'b0;
          end
          // delay line: stage 0 is loaded by the issue, the last stage drives the interface
          dup <= issue && BUG == 1 && rd_left == 1;
          if (issue) last_data <= issue_data;
          dl_v[0]    <= issue || dup;
          dl_data[0] <= issue ? issue_data : last_data;
          for (int k = 1; k < READ_LAT; k++) begin
            dl_v[k] <= dl_v[k-1];
            dl_data[k] <= dl_data[k-1];
          end
        end
      end
      assign readdatavalid = dl_v[READ_LAT-1];
      assign readdata      = dl_data[READ_LAT-1];
    end else begin : g_fixed
      // ---- fixed read latency
      logic [DATA_W-1:0] pipe [0:READ_LAT-1];
      always_ff @(posedge clk) begin
        if (!reset_n) begin
          waitrequest <= 1'b1;
          for (int k = 0; k < READ_LAT; k++) pipe[k] <= '0;
        end else begin
          waitrequest <= rnd_wait;
          if (cmd && !waitrequest) begin
            if (write) mem[address[MEM_AW-1:0]] <= merge(mem[address[MEM_AW-1:0]], writedata, byteenable);
          end
          pipe[0] <= (read && !waitrequest) ? mem[address[MEM_AW-1:0]] : pipe[0];
          for (int k = 1; k < READ_LAT; k++) pipe[k] <= pipe[k-1];
        end
      end
      assign readdata      = (BUG == 3) ? pipe[(READ_LAT > 1) ? READ_LAT - 2 : 0] : pipe[READ_LAT-1];
      assign readdatavalid = 1'b0;
    end
  endgenerate
endmodule
