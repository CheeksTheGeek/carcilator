// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// avm_mem: an Avalon-MM agent memory (docs/ref/avalon). 2**MEM_AW words of DATA_W bits, word addressed.
//   * waitrequest is registered: random (LFSR, WAIT_PCT / 16 of the cycles, also while idle), and HIGH while a command's response phase runs
//     (one command at a time: the response phase of a read burst or of a write with writeresponsevalid blocks new commands).
//   * Writes (and bursts) are applied when accepted, honouring byteenable; the Agent captures address and burstcount on the first beat only
//     (constantBurstBehavior false) and counts the beats itself.
//   * Reads: after 1..LAT_MAX cycles the burst streams out one readdatavalid beat per cycle, with random gaps; data is the memory at that time
//     (no write can intervene: waitrequest is HIGH during the response phase).
//   * [ERR_LO, ERR_HI) answers every transaction starting there with response ERR_RESP (a write changes nothing, a read returns zeros).
//   * LINEWRAP = 1 (linewrapBursts, AV 3.5.5.3): a burst of n words (n a power of two) wraps inside its n-word aligned line; BUG 6 ignores it.
//   * BUG: 1 one extra readdatavalid after the last beat of every read burst (RD-1), 2 response 01 (reserved) on reads (RSP-2),
//     3 writeresponsevalid in the cycle of the last write beat (WRV-2), 4 readdata is X on every read beat (X-3), 5 byteenable ignored (scoreboard), 6 LINEWRAP ignored (read-back scoreboard).
module avm_mem #(
  parameter int DATA_W   = 32,
  parameter int ADDR_W   = 16,
  parameter int MEM_AW   = 10,
  parameter int BURST_W  = 6,
  parameter int WRV      = 1,
  parameter int RESPONSE = 1,
  parameter int WAIT_PCT = 6,
  parameter int LAT_MAX  = 3,
  parameter int GAP_PCT  = 3,
  parameter int ERR_LO   = 0,
  parameter int ERR_HI   = 0,
  parameter int ERR_RESP = 2,
  parameter int LINEWRAP = 0,
  parameter int BUG      = 0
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
  output wire                 writeresponsevalid,
  output logic [1:0]          response,
  output logic                waitrequest
);
  localparam int NB = DATA_W / 8;

  logic [DATA_W-1:0] mem [0:(1<<MEM_AW)-1];
  initial for (int k = 0; k < (1<<MEM_AW); k++) mem[k] = '0;

  logic [15:0] lfsr;
  always_ff @(posedge clk) begin
    if (!reset_n) lfsr <= 16'hACE1;
    else          lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
  end
  wire rnd_wait = (lfsr[3:0] < WAIT_PCT);
  wire rnd_gap  = (lfsr[7:4] < GAP_PCT);
  wire [3:0] rnd_lat = 4'(lfsr[11:8] % LAT_MAX) + 4'd1;

  typedef enum logic [1:0] {IDLE, WBURST, RESP_W, RESP_R} state_t;
  state_t st;
  logic [ADDR_W-1:0]  base;     // word address of the transaction
  logic [BURST_W-1:0] left;     // beats still to accept / to return
  logic [BURST_W-1:0] idx;      // beat index
  logic [3:0]         lat;
  logic [1:0]         rsp;
  logic               extra;
  logic [BURST_W-1:0] tot;      // burst length of the transaction in progress

  // word address of beat i of a burst of n words starting at word a: incrementing, or wrapping inside the n-word line (LINEWRAP, n a power of two)
  function automatic logic [ADDR_W-1:0] beat_adr(input logic [ADDR_W-1:0] a, input logic [BURST_W-1:0] i, input logic [BURST_W-1:0] n);
    logic [ADDR_W-1:0] m;
    m = ADDR_W'(n) - 1'b1;
    if (LINEWRAP != 0 && BUG != 6 && n > 1 && (n & (n - 1'b1)) == '0) beat_adr = (a & ~m) | ((a + ADDR_W'(i)) & m);
    else                                                            beat_adr = a + ADDR_W'(i);
  endfunction

  function automatic logic in_err(input logic [ADDR_W-1:0] a);
    in_err = (ERR_HI > ERR_LO) && (int'(a) >= ERR_LO) && (int'(a) < ERR_HI);
  endfunction

  function automatic logic [DATA_W-1:0] merge(input logic [DATA_W-1:0] old, input logic [DATA_W-1:0] nw, input logic [NB-1:0] s);
    for (int l = 0; l < NB; l++) merge[8*l +: 8] = (s[l] || BUG == 5) ? nw[8*l +: 8] : old[8*l +: 8];
  endfunction

  wire accept = (read || write) && !waitrequest;
  wire [ADDR_W-1:0]  wa    = (st == WBURST) ? beat_adr(base, idx, tot) : address;
  wire               wbad  = (st == WBURST) ? (rsp != 2'd0) : in_err(address);
  wire [BURST_W-1:0] bc    = (burstcount == '0) ? BURST_W'(1) : burstcount;
  wire [BURST_W-1:0] beats = (st == WBURST) ? left : bc;          // beats of the write burst still to accept, this one included
  wire               last  = (beats == 1);
  logic              wrv_q;

  always_ff @(posedge clk) begin
    if (!reset_n) begin
      st <= IDLE; waitrequest <= 1'b1; readdatavalid <= 1'b0; wrv_q <= 1'b0; response <= 2'b00; extra <= 1'b0;
      left <= '0; idx <= '0; lat <= '0; rsp <= '0; base <= '0; tot <= '0;
    end else begin
      readdatavalid <= 1'b0;
      wrv_q <= 1'b0;
      response <= 2'b00;
      case (st)
        IDLE, WBURST: begin
          waitrequest <= rnd_wait;
          if (accept && write) begin
            if (st == IDLE) begin
              base <= address; tot <= bc;
              rsp  <= in_err(address) ? 2'(ERR_RESP) : 2'd0;
              idx  <= BURST_W'(1);
            end else begin
              idx  <= idx + 1'b1;
            end
            if (!wbad) mem[wa[MEM_AW-1:0]] <= merge(mem[wa[MEM_AW-1:0]], writedata, byteenable);
            if (last) begin
              if (WRV != 0) begin st <= RESP_W; waitrequest <= 1'b1; lat <= rnd_lat; end
              else st <= IDLE;
            end else begin
              st <= WBURST; left <= beats - 1'b1;
            end
          end else if (accept && read) begin
            base <= address; tot <= bc; idx <= '0; left <= bc; st <= RESP_R; waitrequest <= 1'b1; lat <= rnd_lat;
            rsp <= in_err(address) ? 2'(ERR_RESP) : 2'd0;
          end
        end
        RESP_W: begin
          waitrequest <= 1'b1;
          if (lat > 1) lat <= lat - 1'b1;
          else begin
            wrv_q <= 1'b1; response <= (RESPONSE != 0) ? rsp : 2'b00;
            st <= IDLE; waitrequest <= rnd_wait;
          end
        end
        RESP_R: begin
          waitrequest <= 1'b1;
          if (lat > 1) lat <= lat - 1'b1;
          else if (left != 0 && !rnd_gap) begin
            readdatavalid <= 1'b1;
            response <= (RESPONSE != 0) ? ((BUG == 2) ? 2'b01 : rsp) : 2'b00;
            idx <= idx + 1'b1; left <= left - 1'b1;
            if (left == 1) begin
              if (BUG == 1) extra <= 1'b1;
              else begin st <= IDLE; waitrequest <= rnd_wait; end
            end
          end else if (left == 0) begin
            // BUG 1: one more beat after the burst
            if (extra) begin readdatavalid <= 1'b1; extra <= 1'b0; end
            st <= IDLE; waitrequest <= rnd_wait;
          end
        end
      endcase
    end
  end

  assign writeresponsevalid = wrv_q || (BUG == 3 && WRV != 0 && accept && write && last);

  // read data of the beat being returned (registered together with readdatavalid through `idx`: the memory word at base + idx - 1 is stable
  // because no write can be accepted during the response phase)
  wire [ADDR_W-1:0] ra = beat_adr(base, idx - 1'b1, tot);
  wire [DATA_W-1:0] rd_word = (rsp != 2'd0) ? '0 : mem[ra[MEM_AW-1:0]];
  assign readdata = (BUG == 4) ? 'x : rd_word;
endmodule
