// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// tl_mem: a TileLink TL-UL / TL-UH slave memory (docs/ref/tilelink). 2**MEM_AW bus words at address 0, one request at a time.
//   * TL-UL (UH = 0): Get, PutFullData, PutPartialData of at most one bus word.
//   * TL-UH (UH = 1): bursts of Get / Put (the beats of a Put are written as they are accepted; the AccessAck follows the last beat), ArithmeticData
//     and LogicalData (sizes 1, 2, 4, 8 bytes within the bus word; the old value is returned), Intent (HintAck).
//   * a_ready is HIGH only while the slave is idle or collecting the beats of a Put; the response starts 0..WAIT_MAX cycles after the request.
//   * BUG: 1 d_source of every response is wrong (D-3), 2 d_size of every AccessAckData is one too small (D-4), 3 a Get is answered with AccessAck
//     (D-4), 4 corrupt asserted on every AccessAck (D-5), 5 PutPartialData writes every active lane (scoreboard), 6 ADD returns a wrong sum (scoreboard).
module tl_mem #(
  parameter int DATA_W   = 64,
  parameter int ADDR_W   = 32,
  parameter int MEM_AW   = 10,
  parameter int SRC_W    = 4,
  parameter int SIZE_W   = 3,
  parameter int UH       = 1,
  parameter int WAIT_MAX = 3,
  parameter int BUG      = 0
) (
  input  logic                clock,
  input  logic                reset,
  input  logic                a_valid,
  output logic                a_ready,
  input  logic [2:0]          a_opcode,
  input  logic [2:0]          a_param,
  input  logic [SIZE_W-1:0]   a_size,
  input  logic [SRC_W-1:0]    a_source,
  input  logic [ADDR_W-1:0]   a_address,
  input  logic [DATA_W/8-1:0] a_mask,
  input  logic [DATA_W-1:0]   a_data,
  input  logic                a_corrupt,
  output logic                d_valid,
  input  logic                d_ready,
  output logic [2:0]          d_opcode,
  output logic [1:0]          d_param,
  output logic [SIZE_W-1:0]   d_size,
  output logic [SRC_W-1:0]    d_source,
  output logic                d_denied,
  output logic [DATA_W-1:0]   d_data,
  output logic                d_corrupt
);
  localparam int W    = DATA_W / 8;
  localparam int LOGW = $clog2(W);

  logic [DATA_W-1:0] mem [0:(1<<MEM_AW)-1];
  initial for (int k = 0; k < (1<<MEM_AW); k++) mem[k] = '0;

  logic [15:0] lfsr;
  always_ff @(posedge clock) begin
    if (reset) lfsr <= 16'hACE1;
    else       lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
  end

  typedef enum logic [1:0] {IDLE, RXD, WAITR, TX} st_t;
  st_t st;
  logic [2:0]          op;
  logic [2:0]          prm;
  logic [SIZE_W-1:0]   sz;
  logic [SRC_W-1:0]    src;
  logic [ADDR_W-1:0]   adr;
  logic [15:0]         nbeats, beat;      // beats of the request data / of the response
  logic [3:0]          wcnt;
  logic [DATA_W-1:0]   old_q;             // atomic: the old value, aligned to its lanes

  function automatic logic [15:0] beats_of(input logic [SIZE_W-1:0] s);
    logic [15:0] n;
    n = (16'd1 << s) >> LOGW;
    beats_of = (n == 0) ? 16'd1 : n;
  endfunction

  function automatic logic [DATA_W-1:0] merge(input logic [DATA_W-1:0] old, input logic [DATA_W-1:0] nw, input logic [W-1:0] m);
    for (int l = 0; l < W; l++) merge[8*l +: 8] = m[l] ? nw[8*l +: 8] : old[8*l +: 8];
  endfunction

  function automatic logic [63:0] sx(input logic [63:0] v, input logic [1:0] z);
    case (z)
      2'd0: sx = {{56{v[7]}},  v[7:0]};
      2'd1: sx = {{48{v[15]}}, v[15:0]};
      2'd2: sx = {{32{v[31]}}, v[31:0]};
      default: sx = v;
    endcase
  endfunction

  function automatic logic [63:0] trunc(input logic [63:0] v, input logic [1:0] z);
    case (z)
      2'd0: trunc = {56'd0, v[7:0]};
      2'd1: trunc = {48'd0, v[15:0]};
      2'd2: trunc = {32'd0, v[31:0]};
      default: trunc = v;
    endcase
  endfunction

  function automatic logic [63:0] alu(input logic arith, input logic [2:0] p, input logic [1:0] z, input logic [63:0] o, input logic [63:0] x);
    logic [63:0] ot, xt, r;
    ot = trunc(o, z); xt = trunc(x, z);
    if (arith) begin
      case (p)
        3'd0:    r = ($signed(sx(ot, z)) <= $signed(sx(xt, z))) ? ot : xt;
        3'd1:    r = ($signed(sx(ot, z)) >= $signed(sx(xt, z))) ? ot : xt;
        3'd2:    r = (ot <= xt) ? ot : xt;
        3'd3:    r = (ot >= xt) ? ot : xt;
        default: r = ot + xt;
      endcase
    end else begin
      case (p)
        3'd0:    r = ot ^ xt;
        3'd1:    r = ot | xt;
        3'd2:    r = ot & xt;
        default: r = xt;
      endcase
    end
    alu = trunc(r, z);
  endfunction

  wire [MEM_AW-1:0] widx = adr[MEM_AW+LOGW-1:LOGW] + MEM_AW'(beat);
  wire [LOGW-1:0]   lane = adr[LOGW-1:0];
  wire [W-1:0]      full_active = (a_size >= LOGW) ? {W{1'b1}} : (((W'(1) << (1 << a_size)) - 1) << a_address[LOGW-1:0]);

  assign a_ready = (st == IDLE) || (st == RXD);

  // response (registered)
  always_ff @(posedge clock) begin
    if (reset) begin
      st <= IDLE; d_valid <= 1'b0; d_opcode <= '0; d_param <= '0; d_size <= '0; d_source <= '0; d_denied <= 1'b0; d_data <= '0; d_corrupt <= 1'b0;
      op <= '0; prm <= '0; sz <= '0; src <= '0; adr <= '0; nbeats <= '0; beat <= '0; wcnt <= '0; old_q <= '0;
    end else begin
      case (st)
        IDLE, RXD: begin
          if (a_valid) begin
            logic [2:0]        o;
            logic [SIZE_W-1:0] s;
            logic [ADDR_W-1:0] a;
            logic [15:0]       b;
            logic [15:0]       nb;
            o = (st == IDLE) ? a_opcode : op;
            s = (st == IDLE) ? a_size : sz;
            a = (st == IDLE) ? a_address : adr;
            b = (st == IDLE) ? 16'd0 : beat;
            if (st == IDLE) begin
              op <= a_opcode; prm <= a_param; sz <= a_size; src <= a_source; adr <= a_address;
            end
            nb = beats_of(s);
            case (o)
              3'd0, 3'd1: begin
                // Put: write the beat now
                mem[a[MEM_AW+LOGW-1:LOGW] + MEM_AW'(b)] <= merge(mem[a[MEM_AW+LOGW-1:LOGW] + MEM_AW'(b)], a_data, (o == 3'd0 || BUG == 5) ? ((s >= LOGW) ? {W{1'b1}} : (((W'(1) << (1 << s)) - 1) << a[LOGW-1:0])) : a_mask);
                if (b + 1 == nb) begin st <= WAITR; wcnt <= 4'(lfsr[3:0] % (WAIT_MAX + 1)); beat <= '0; nbeats <= 16'd1; end
                else begin st <= RXD; beat <= b + 1; end
              end
              3'd2, 3'd3: begin
                // atomic on one bus word: old value now, new value written
                begin
                  logic [63:0] ov, xv, rv;
                  logic [DATA_W-1:0] w0, nw;
                  logic [1:0] z;
                  z = 2'(s);
                  w0 = mem[a[MEM_AW+LOGW-1:LOGW]];
                  ov = 64'(w0 >> (8 * a[LOGW-1:0]));
                  xv = 64'(a_data >> (8 * a[LOGW-1:0]));
                  rv = alu(o == 3'd2, a_param, z, ov, xv);
                  if (BUG == 6 && o == 3'd2 && a_param == 3'd4) rv = rv + 64'd1;
                  nw = w0;
                  for (int l = 0; l < 8; l++)
                    if (l < (1 << s)) nw[8*(int'(a[LOGW-1:0]) + l) +: 8] = rv[8*l +: 8];
                  mem[a[MEM_AW+LOGW-1:LOGW]] <= nw;
                  old_q <= w0;
                end
                st <= WAITR; wcnt <= 4'(lfsr[3:0] % (WAIT_MAX + 1)); beat <= '0; nbeats <= 16'd1;
              end
              default: begin
                // Get, Intent: single beat request
                st <= WAITR; wcnt <= 4'(lfsr[3:0] % (WAIT_MAX + 1)); beat <= '0;
                nbeats <= (o == 3'd4) ? nb : 16'd1;
              end
            endcase
          end
        end
        WAITR: begin
          if (wcnt != 0) wcnt <= wcnt - 4'd1;
          else begin
            st <= TX; beat <= '0;
            d_valid <= 1'b1; d_param <= '0; d_denied <= 1'b0; d_corrupt <= 1'b0;
            d_source <= (BUG == 1) ? (src ^ SRC_W'(1)) : src;
            d_size <= sz;
            case (op)
              3'd0, 3'd1: begin d_opcode <= 3'd0; d_data <= '0; d_corrupt <= (BUG == 4); end
              3'd2, 3'd3: begin d_opcode <= 3'd1; d_data <= old_q; end
              3'd4: begin
                d_opcode <= (BUG == 3) ? 3'd0 : 3'd1; d_data <= mem[adr[MEM_AW+LOGW-1:LOGW]];
                if (BUG == 2) d_size <= sz - 1'b1;
              end
              default: begin d_opcode <= 3'd2; d_data <= '0; end
            endcase
          end
        end
        TX: begin
          if (d_valid && d_ready) begin
            if (beat + 1 == nbeats) begin d_valid <= 1'b0; st <= IDLE; end
            else begin beat <= beat + 1; d_data <= mem[adr[MEM_AW+LOGW-1:LOGW] + MEM_AW'(beat) + MEM_AW'(1)]; end
          end
        end
      endcase
    end
  end
endmodule
