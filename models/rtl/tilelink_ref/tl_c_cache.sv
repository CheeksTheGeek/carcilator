// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// tl_c_cache: a TL-C caching client (docs/ref/tilelink) in RTL. N_LINES blocks of 64 bytes at BASE; one operation at a time on a pseudo-random
// line: a load, a store, or an eviction. The client owns one 64-bit word of every block (word WORD) and checks it against its own record: a load
// of a block it holds must return the last value this client stored there (the initial memory pattern before the first store). The other words
// of the block belong to other agents and travel unchecked (they are checked by those agents, and by the golden scoreboard of the Rust clients).
//   * Acquire (A) NtoB / NtoT / BtoT -> GrantData or Grant (D) -> GrantAck (E).
//   * Probe (B) is answered when no Release is outstanding: ProbeAck, or ProbeAckData with the dirty block (C), with the permissions it has.
//   * Release / ReleaseData (C) TtoN, TtoB, BtoN -> ReleaseAck (D); Probes are held back until the ReleaseAck.
//   * BUG: 1 a ProbeAck of a Branch copy reports TtoN (C-5), 2 the GrantAck carries the wrong sink (E-1), 3 a dirty block probed down is answered with
//     ProbeAck, the data is lost (data scoreboard), 4 a dirty block is released with Release, the data is lost (data scoreboard).
//     5 a written-back block carries a flipped bit in word 0, a word this client does not own (only the golden scoreboard's tap on the link sees it).
module tl_c_cache #(
  parameter int DATA_W  = 128,
  parameter int ADDR_W  = 32,
  parameter int N_LINES = 4,
  parameter logic [31:0] BASE = 32'h8000_0000,
  parameter int ID      = 5,
  parameter int WORD    = 4,
  parameter int N_OPS   = 300,
  parameter int SRC_W   = 4,
  parameter int SINK_W  = 3,
  parameter int SIZE_W  = 3,
  parameter int BUG     = 0
) (
  input  logic                clock,
  input  logic                reset,
  // A (out)
  output logic                a_valid,
  input  logic                a_ready,
  output logic [2:0]          a_opcode,
  output logic [2:0]          a_param,
  output logic [SIZE_W-1:0]   a_size,
  output logic [SRC_W-1:0]    a_source,
  output logic [ADDR_W-1:0]   a_address,
  output logic [DATA_W/8-1:0] a_mask,
  output logic [DATA_W-1:0]   a_data,
  output logic                a_corrupt,
  // B (in)
  input  logic                b_valid,
  output logic                b_ready,
  input  logic [2:0]          b_opcode,
  input  logic [2:0]          b_param,
  input  logic [SIZE_W-1:0]   b_size,
  input  logic [SRC_W-1:0]    b_source,
  input  logic [ADDR_W-1:0]   b_address,
  input  logic [DATA_W/8-1:0] b_mask,
  input  logic [DATA_W-1:0]   b_data,
  input  logic                b_corrupt,
  // C (out)
  output logic                c_valid,
  input  logic                c_ready,
  output logic [2:0]          c_opcode,
  output logic [2:0]          c_param,
  output logic [SIZE_W-1:0]   c_size,
  output logic [SRC_W-1:0]    c_source,
  output logic [ADDR_W-1:0]   c_address,
  output logic [DATA_W-1:0]   c_data,
  output logic                c_corrupt,
  // D (in)
  input  logic                d_valid,
  output logic                d_ready,
  input  logic [2:0]          d_opcode,
  input  logic [1:0]          d_param,
  input  logic [SIZE_W-1:0]   d_size,
  input  logic [SRC_W-1:0]    d_source,
  input  logic [SINK_W-1:0]   d_sink,
  input  logic                d_denied,
  input  logic [DATA_W-1:0]   d_data,
  input  logic                d_corrupt,
  // E (out)
  output logic                e_valid,
  input  logic                e_ready,
  output logic [SINK_W-1:0]   e_sink,
  output logic                done,
  output logic                fail,
  // store events (one pulse per store, one cycle after the copy changed): the line and the new value of this client's word. The golden
  // scoreboard's tap on the link feeds them to the golden, so that the words of this client are checked like the words of the model clients.
  output logic                st_valid,
  output logic [7:0]          st_line,
  output logic [63:0]         st_val
);
  localparam int BEATS = 512 / DATA_W;

  logic [1:0]   perm  [0:N_LINES-1];     // 0 N, 1 B, 2 T
  logic         dirty [0:N_LINES-1];
  logic [511:0] ldata [0:N_LINES-1];
  logic [63:0]  expw  [0:N_LINES-1];

  function automatic logic [63:0] init_word(input int line);
    init_word = (64'(line) * 64'h9E37_79B9_7F4A_7C15) ^ (64'(WORD) << 56) ^ 64'h1234_5678;
  endfunction

  initial begin
    for (int i = 0; i < N_LINES; i++) begin
      perm[i] = 2'd0; dirty[i] = 1'b0; ldata[i] = '0; expw[i] = init_word(i);
    end
  end

  logic [15:0] lfsr;
  always_ff @(posedge clock) begin
    if (reset) lfsr <= 16'hBEEF ^ 16'(ID * 16'h1111);
    else       lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
  end

  typedef enum logic [2:0] {S_IDLE, S_A, S_DWAIT, S_E, S_REL, S_RELWAIT, S_PROBE} st_t;
  st_t st, ret;
  int          ln;              // line of the current operation
  logic [1:0]  kind;            // 0 load, 1 store, 2 evict
  logic        want_t;
  logic [31:0] ops;
  logic [47:0] counter;
  logic [SINK_W-1:0] sink_q;
  logic [511:0] gbuf;
  int          beat;
  logic        keep;
  // probe latch
  logic        pb_valid;
  logic [2:0]  pb_op, pb_param;
  logic [SRC_W-1:0] pb_src;
  int          pb_line;
  logic [1:0]  pb_new, pb_cur;
  logic        pb_data;
  logic [2:0]  pb_c_param;
  logic [511:0] pb_buf;
  // release in flight
  logic        rel_out;
  logic [1:0]  rel_new;
  logic [2:0]  rel_param;
  logic        rel_data;
  logic [511:0] rel_buf;
  logic [31:0] errs;

  assign b_ready = !pb_valid;
  assign d_ready = (st == S_DWAIT) || (st == S_RELWAIT);
  assign done    = (ops >= N_OPS) && (st == S_IDLE) && !pb_valid && !rel_out;
  assign fail    = (errs != 0);

  // channel A
  assign a_valid   = (st == S_A);
  assign a_opcode  = 3'd6;
  assign a_param   = want_t ? ((perm[ln] == 2'd1) ? 3'd2 : 3'd1) : 3'd0;
  assign a_size    = SIZE_W'(6);
  assign a_source  = '0;
  assign a_address = ADDR_W'(BASE) + ADDR_W'(ln * 64);
  assign a_mask    = '1;
  assign a_data    = '0;
  assign a_corrupt = 1'b0;
  // channel E
  assign e_valid = (st == S_E);
  assign e_sink  = (BUG == 2) ? (sink_q ^ SINK_W'(1)) : sink_q;
  // channel C: a probe response or a release
  wire c_probe = (st == S_PROBE);
  assign c_valid   = c_probe || (st == S_REL);
  assign c_opcode  = c_probe ? (pb_data ? 3'd5 : 3'd4) : (rel_data ? 3'd7 : 3'd6);
  assign c_param   = c_probe ? pb_c_param : rel_param;
  assign c_size    = SIZE_W'(6);
  assign c_source  = c_probe ? pb_src : SRC_W'(8);
  assign c_address = ADDR_W'(BASE) + ADDR_W'((c_probe ? pb_line : ln) * 64);
  wire [DATA_W-1:0] c_beat = c_probe ? pb_buf[beat * DATA_W +: DATA_W] : rel_buf[beat * DATA_W +: DATA_W];
  assign c_data    = (BUG == 5 && beat == 0) ? (c_beat ^ DATA_W'(1)) : c_beat;
  assign c_corrupt = 1'b0;

  function automatic logic [2:0] trans(input logic [1:0] f, input logic [1:0] t);
    case ({f, t})
      {2'd2, 2'd1}: trans = 3'd0;   // TtoB
      {2'd2, 2'd0}: trans = 3'd1;   // TtoN
      {2'd1, 2'd0}: trans = 3'd2;   // BtoN
      {2'd2, 2'd2}: trans = 3'd3;   // TtoT
      {2'd1, 2'd1}: trans = 3'd4;   // BtoB
      default:      trans = 3'd5;   // NtoN
    endcase
  endfunction

  wire [31:0] bline_off = b_address - BASE;
  wire [63:0] val_new   = {16'(ID + 1), counter};

  always_ff @(posedge clock) begin
    if (reset) begin
      st <= S_IDLE; ret <= S_IDLE; ln <= 0; kind <= '0; want_t <= 1'b0; ops <= '0; counter <= 48'd1; sink_q <= '0; gbuf <= '0; beat <= 0; keep <= 1'b0;
      pb_valid <= 1'b0; pb_op <= '0; pb_param <= '0; pb_src <= '0; pb_line <= 0; pb_new <= '0; pb_cur <= '0; pb_data <= 1'b0; pb_c_param <= '0; pb_buf <= '0;
      rel_out <= 1'b0; rel_new <= '0; rel_param <= '0; rel_data <= 1'b0; rel_buf <= '0; errs <= '0;
      st_valid <= 1'b0; st_line <= '0; st_val <= '0;
    end else begin
      st_valid <= 1'b0;
      // latch a Probe
      if (b_valid && b_ready) begin
        pb_valid <= 1'b1; pb_op <= b_opcode; pb_param <= b_param; pb_src <= b_source; pb_line <= int'(bline_off >> 6);
      end
      case (st)
        S_IDLE: begin
          if (pb_valid && !rel_out) begin
            // answer the Probe with the permissions held now
            logic [1:0] cur, cap, nw;
            cur = perm[pb_line];
            cap = (pb_param == 3'd0) ? 2'd2 : (pb_param == 3'd1) ? 2'd1 : 2'd0;
            nw  = (cur < cap) ? cur : cap;
            pb_cur <= cur; pb_new <= nw;
            pb_data <= (nw != cur) && (cur == 2'd2) && dirty[pb_line] && (pb_op == 3'd6) && (BUG != 3);
            pb_c_param <= (BUG == 1 && cur == 2'd1) ? 3'd1 : trans(cur, nw);
            pb_buf <= ldata[pb_line];
            beat <= 0; ret <= S_IDLE; st <= S_PROBE;
          end else if (ops < N_OPS) begin
            // start an operation
            int l;
            l = int'(lfsr[7:0]) % N_LINES;
            ln <= l;
            if (lfsr[11:8] < 4'd6) begin
              kind <= 2'd0; want_t <= 1'b0;
              if (perm[l] >= 2'd1) begin kind <= 2'd0; ln <= l; ops <= ops + 1;
                if (ldata[l][WORD*64 +: 64] !== expw[l]) begin errs <= errs + 1;
                  $display("TL-RTLC %m: SCOREBOARD load line %0d: word %0d = %h, expected %h (stale data)", l, WORD, ldata[l][WORD*64 +: 64], expw[l]); end
              end else st <= S_A;
            end else if (lfsr[11:8] < 4'd12) begin
              kind <= 2'd1; want_t <= 1'b1;
              if (perm[l] == 2'd2) begin
                ldata[l][WORD*64 +: 64] <= val_new; expw[l] <= val_new; dirty[l] <= 1'b1; counter <= counter + 48'd1; ops <= ops + 1;
                st_valid <= 1'b1; st_line <= 8'(l); st_val <= val_new;
              end else st <= S_A;
            end else begin
              kind <= 2'd2;
              if (perm[l] != 2'd0) begin
                keep <= lfsr[13];
                rel_data <= dirty[l] && (BUG != 4);
                rel_buf <= ldata[l];
                rel_new <= (perm[l] == 2'd2 && lfsr[13]) ? 2'd1 : 2'd0;
                rel_param <= (perm[l] == 2'd2) ? (lfsr[13] ? 3'd0 : 3'd1) : 3'd2;
                beat <= 0; st <= S_REL;
              end else ops <= ops + 1;
            end
          end
        end
        S_A: begin
          if (a_valid && a_ready) begin st <= S_DWAIT; beat <= 0; end
          else if (pb_valid && !rel_out) begin
            logic [1:0] cur, cap, nw;
            cur = perm[pb_line];
            cap = (pb_param == 3'd0) ? 2'd2 : (pb_param == 3'd1) ? 2'd1 : 2'd0;
            nw  = (cur < cap) ? cur : cap;
            pb_cur <= cur; pb_new <= nw;
            pb_data <= (nw != cur) && (cur == 2'd2) && dirty[pb_line] && (pb_op == 3'd6) && (BUG != 3);
            pb_c_param <= (BUG == 1 && cur == 2'd1) ? 3'd1 : trans(cur, nw);
            pb_buf <= ldata[pb_line];
            beat <= 0; ret <= S_A; st <= S_PROBE;
          end
        end
        S_DWAIT: begin
          if (pb_valid && !rel_out && !d_valid) begin
            logic [1:0] cur, cap, nw;
            cur = perm[pb_line];
            cap = (pb_param == 3'd0) ? 2'd2 : (pb_param == 3'd1) ? 2'd1 : 2'd0;
            nw  = (cur < cap) ? cur : cap;
            pb_cur <= cur; pb_new <= nw;
            pb_data <= (nw != cur) && (cur == 2'd2) && dirty[pb_line] && (pb_op == 3'd6) && (BUG != 3);
            pb_c_param <= (BUG == 1 && cur == 2'd1) ? 3'd1 : trans(cur, nw);
            pb_buf <= ldata[pb_line];
            beat <= 0; ret <= S_DWAIT; st <= S_PROBE;
          end else if (d_valid && d_ready) begin
            if (d_opcode == 3'd5) begin
              logic [511:0] full;
              full = gbuf;
              full[beat * DATA_W +: DATA_W] = d_data;
              gbuf <= full;
              if (beat + 1 == BEATS) begin
                ldata[ln] <= full;
                perm[ln] <= (d_param == 2'd0) ? 2'd2 : (d_param == 2'd1) ? 2'd1 : 2'd0;
                sink_q <= d_sink; st <= S_E; beat <= 0;
              end else beat <= beat + 1;
            end else if (d_opcode == 3'd4) begin
              perm[ln] <= (d_param == 2'd0) ? 2'd2 : (d_param == 2'd1) ? 2'd1 : 2'd0;
              sink_q <= d_sink; st <= S_E;
            end
          end
        end
        S_E: begin
          if (e_valid && e_ready) begin
            if (kind == 2'd0) begin
              if (ldata[ln][WORD*64 +: 64] !== expw[ln]) begin
                errs <= errs + 1;
                $display("TL-RTLC %m: SCOREBOARD load line %0d: word %0d = %h, expected %h (stale data)", ln, WORD, ldata[ln][WORD*64 +: 64], expw[ln]);
              end
            end else begin
              ldata[ln][WORD*64 +: 64] <= val_new;
              expw[ln] <= val_new;
              dirty[ln] <= 1'b1;
              counter <= counter + 48'd1;
              st_valid <= 1'b1; st_line <= 8'(ln); st_val <= val_new;
            end
            ops <= ops + 1;
            st <= S_IDLE;
          end
        end
        S_PROBE: begin
          if (c_valid && c_ready) begin
            if (!pb_data || beat + 1 == BEATS) begin
              // the Probe is done: take the new permissions
              perm[pb_line] <= pb_new;
              if (pb_new != pb_cur) dirty[pb_line] <= 1'b0;
              pb_valid <= 1'b0;
              st <= ret; beat <= 0;
            end else beat <= beat + 1;
          end
        end
        S_REL: begin
          if (c_valid && c_ready) begin
            if (!rel_data || beat + 1 == BEATS) begin
              perm[ln] <= rel_new; dirty[ln] <= 1'b0;
              rel_out <= 1'b1; st <= S_RELWAIT; beat <= 0;
            end else beat <= beat + 1;
          end
        end
        S_RELWAIT: begin
          if (d_valid && d_ready && d_opcode == 3'd6) begin rel_out <= 1'b0; ops <= ops + 1; st <= S_IDLE; end
        end
        default: st <= S_IDLE;
      endcase
    end
  end
endmodule
