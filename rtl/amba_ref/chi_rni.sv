// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// CHI Request Node, I/O coherent (RN-I style): one requester with the link layer of IHI0050 Issue E.b chapter 14 (L-credits, LINKACTIVE
// handshakes, link flits returning credits at shutdown) and the flit formats of Tables 13-6 .. 13-9 for NodeID_Width 7, Req_Addr_Width 48,
// 256-bit data (REQ 135, RSP 65, DAT 370 bits). One transaction at a time:
//   ReadOnce (0x03)          line of the coherent area;  CompData, two beats (DataID 0 and 2)
//   WriteUniquePtl (0x18)    32 B (half a line, word-granular byte enables) of an owned line;   DBIDResp / CompDBIDResp / Comp, NonCopyBackWrData
//   WriteUniqueFull (0x19)   a whole owned line
//   ReadNoSnp (0x04) / WriteNoSnpFull (0x1D)  the two non-snoopable lines above the coherent area (always owned)
// Request Retry (RetryAck, PCrdGrant, resend with AllowRetry = 0 and the granted PCrdType) is handled.
// Owned lines (OWN_LO .. N_LINES-1 and the two above) are written by this node only: it keeps the content it wrote and compares every read
// of one of them (its own scoreboard). Memory line l starts with the 64-bit words 0x10000000 + 8 l + w.
// FLITPEND is driven in the cycle before FLITV (IHI0050 E.b 14.4): a flit is chosen (and its credit spent) in one cycle, FLITPEND is high in that
// cycle and FLITV with the flit follows in the next.
// FAULT = 1 (or +RNI_FAULT=1): once, after 20 operations, one request-channel link flit more than the credits held is sent (rule LNK-1 at the pins).
// FAULT = 2 (+RNI_FAULT=2): once, after 20 operations, FLITV of a request flit is driven as X (the model rule X-1 of the pin monitor).
// XDATA = 1: byte 0 of word 2 of every payload written carries unknown bits (4'bx): the read-back comparison is 4-state exact (!==), so the
// line only reads back clean when the unknown bits travelled through Home and memory unchanged.
// FAULT = 3 (+RNI_FAULT=3): once, after 20 operations, the write data of a Direct Write-data Transfer (DBIDResp from the Subordinate) is sent to the Home instead
// of the node that sent the DBIDResp (rule DWT-2 of the pin monitor).
// done: all N_OPS operations finished; err: sticky read-back mismatch; checked: owned-line read-backs compared.
module chi_rni #(
  parameter int ID = 3,
  parameter int HN_ID = 10,
  parameter int N_LINES = 8,
  parameter int OWN_LO = 5,
  parameter int N_OPS = 2000,
  parameter int SEED = 1,
  parameter int ISSUE_PCT = 30,
  parameter int FAULT = 0,
  parameter int XDATA = 0,
  parameter logic [47:0] BASE = 48'h4000_0000
) (
  input  logic         aclk,
  input  logic         aresetn,
  output logic         txreqflitpend,
  output logic         txreqflitv,
  output logic [134:0] txreqflit,
  input  logic         txreqlcrdv,
  output logic         txrspflitpend,
  output logic         txrspflitv,
  output logic [64:0]  txrspflit,
  input  logic         txrsplcrdv,
  output logic         txdatflitpend,
  output logic         txdatflitv,
  output logic [369:0] txdatflit,
  input  logic         txdatlcrdv,
  input  logic         rxrspflitpend,
  input  logic         rxrspflitv,
  input  logic [64:0]  rxrspflit,
  output logic         rxrsplcrdv,
  input  logic         rxdatflitpend,
  input  logic         rxdatflitv,
  input  logic [369:0] rxdatflit,
  output logic         rxdatlcrdv,
  output logic         txsactive,
  input  logic         rxsactive,
  output logic         txlinkactivereq,
  input  logic         txlinkactiveack,
  input  logic         rxlinkactivereq,
  output logic         rxlinkactiveack,
  output logic         done,
  output logic         err,
  output logic [31:0]  checked,
  output logic [31:0]  ops
);
  localparam int CAP = 4;
  localparam int TOTAL = N_LINES + 2;
  localparam int N_OWN = N_LINES - OWN_LO;

  typedef enum logic [2:0] {S_IDLE, S_REQ, S_WAIT, S_RETRY, S_DATA} state_t;
  state_t state;

  // ---- link layer
  logic [31:0] cyc;
  logic        tx_run, rx_run, deact, fault_done, fault_burst;
  logic [4:0]  cr_req, cr_rsp, cr_dat;
  logic [4:0]  pend_rsp, pend_dat;
  // the flit chosen this cycle (internal) and the output stage that drives it one cycle later
  logic        txreqv_i, txrspv_i, txdatv_i, xfault_done;
  logic [134:0] txreq_i;
  logic [64:0]  txrsp_i;
  logic [369:0] txdat_i;
  logic [3:0]  fault_n;

  // ---- operation
  logic [31:0] lfsr;
  logic [6:0]  r_op;
  logic [7:0]  r_line;
  logic [11:0] r_txn, txn_ctr;
  logic [63:0] r_pay [0:7];
  logic [31:0] r_be;
  logic [1:0]  r_id0, r_nbeats;
  logic        r_ptl, r_is_write, r_nosnp, r_allow_retry;
  logic [3:0]  r_pcrd;
  logic        comp, dbid_v, dsent, retry_v;
  logic [11:0] dbid;
  logic [6:0]  dbid_src;
  logic [3:0]  retry_p;
  logic [3:0]  grants [0:15];
  logic [1:0]  beats_got;
  logic [63:0] rbuf [0:7];
  logic [1:0]  dbeat;
  logic [31:0] n_done, n_checked;
  logic        sticky_err;
  logic [63:0] tok;
  logic [63:0] exp_mem [0:TOTAL*8-1];

  function automatic logic [31:0] step(input logic [31:0] x);
    logic [31:0] y;
    y = x ^ (x << 13);
    y = y ^ (y >> 17);
    y = y ^ (y << 5);
    return y;
  endfunction

  logic [31:0] r [0:7];
  always_comb begin
    r[0] = step(lfsr);
    for (int i = 1; i < 8; i++) r[i] = step(r[i-1]);
  end

  int fault_arg;
  initial begin
    fault_arg = FAULT;
    if ($value$plusargs("RNI_FAULT=%d", fault_arg)) ;
    for (int l = 0; l < TOTAL; l++)
      for (int w = 0; w < 8; w++) exp_mem[l*8 + w] = 64'h1000_0000 + l*8 + w;
  end

  logic        dwtf_done;
  wire         dwtf_now = (fault_arg == 3) && !dwtf_done && (n_done >= 20) && (dbid_src != 7'(HN_ID));
  wire [6:0]   wtgt = dwtf_now ? 7'(HN_ID) : dbid_src;
  assign done = (n_done >= N_OPS) && (state == S_IDLE);
  assign err = sticky_err;
  assign checked = n_checked;
  assign ops = n_done;
  assign txsactive = 1'b1;

  // the REQ flit of the current operation
  function automatic logic [134:0] req_flit(input logic [6:0] opc, input logic [11:0] txn, input logic [47:0] addr, input logic [2:0] size,
                                            input logic allow_retry, input logic [3:0] pcrd, input logic snp);
    return {1'b0, 2'b0, 1'b0, 1'b0, 8'b0, snp, 4'b0101, pcrd, 2'b0, allow_retry, 1'b0, 1'b0, addr, size, opc, 12'b0, 1'b0, 7'b0, txn,
            7'(ID), 7'(HN_ID), 4'b0};
  endfunction

  function automatic logic [369:0] dat_flit(input logic [6:0] tgt, input logic [11:0] txn, input logic [11:0] dbid_f, input logic [1:0] dataid,
                                            input logic [31:0] be, input logic [255:0] data);
    return {data, be, 1'b0, 2'b0, 8'b0, 2'b0, dataid, 2'b0, dbid_f, 3'b0, 4'b0, 3'b0, 2'b0, 4'(3), 7'b0, txn, 7'(ID), tgt, 4'b0};
  endfunction

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      state <= S_IDLE;
      cyc <= 32'd0;
      tx_run <= 1'b0; rx_run <= 1'b0; deact <= 1'b0; fault_done <= 1'b0; fault_burst <= 1'b0; fault_n <= 4'd0;
      cr_req <= 5'd0; cr_rsp <= 5'd0; cr_dat <= 5'd0; pend_rsp <= 5'd0; pend_dat <= 5'd0;
      txreqflitv <= 1'b0; txreqflitpend <= 1'b0; txreqflit <= '0; txreqv_i <= 1'b0; txreq_i <= '0;
      txrspflitv <= 1'b0; txrspflitpend <= 1'b0; txrspflit <= '0; txrspv_i <= 1'b0; txrsp_i <= '0;
      txdatflitv <= 1'b0; txdatflitpend <= 1'b0; txdatflit <= '0; txdatv_i <= 1'b0; txdat_i <= '0;
      xfault_done <= 1'b0;
      dwtf_done <= 1'b0;
      rxrsplcrdv <= 1'b0; rxdatlcrdv <= 1'b0;
      txlinkactivereq <= 1'b0; rxlinkactiveack <= 1'b0;
      lfsr <= 32'h2545_f491 ^ SEED;
      txn_ctr <= 12'd0; n_done <= 32'd0; n_checked <= 32'd0; sticky_err <= 1'b0;
      tok <= 64'h7000_0000 + (64'(ID) << 36);
      comp <= 1'b0; dbid_v <= 1'b0; dsent <= 1'b0; retry_v <= 1'b0; beats_got <= 2'b0; dbeat <= 2'b0;
      for (int i = 0; i < 16; i++) grants[i] <= 4'd0;
    end else begin : run
      logic [4:0] n_req, n_rsp, n_dat, n_prsp, n_pdat;
      logic       send_req, send_rsp, send_dat;
      logic [6:0] rsp_opc, dat_opc;
      cyc <= cyc + 32'd1;
      // ---- credits: pulses received, flits sent this cycle (a credit received now is usable from the next cycle)
      n_req = cr_req + 5'(txreqlcrdv);
      n_rsp = cr_rsp + 5'(txrsplcrdv);
      n_dat = cr_dat + 5'(txdatlcrdv);
      n_prsp = pend_rsp;
      n_pdat = pend_dat;
      send_req = 1'b0; send_rsp = 1'b0; send_dat = 1'b0;
      txreqv_i <= 1'b0; txreqflitpend <= 1'b0;
      txrspv_i <= 1'b0; txrspflitpend <= 1'b0;
      txdatv_i <= 1'b0; txdatflitpend <= 1'b0;
      // output stage: the flit chosen in the previous cycle (its FLITPEND was high then)
      txreqflitv <= txreqv_i; txreqflit <= txreq_i;
      txrspflitv <= txrspv_i; txrspflit <= txrsp_i;
      txdatflitv <= txdatv_i; txdatflit <= txdat_i;
      if (fault_arg == 2 && !xfault_done && txreqv_i && n_done >= 20) begin txreqflitv <= 1'bx; xfault_done <= 1'b1; end
      rxrsplcrdv <= 1'b0; rxdatlcrdv <= 1'b0;

      // ---- link handshakes
      if (cyc == 32'd2) txlinkactivereq <= 1'b1;
      if (txlinkactivereq && txlinkactiveack) tx_run <= 1'b1;
      if (rxlinkactivereq && !rxlinkactiveack && !rx_run) rxlinkactiveack <= 1'b1;
      if (rxlinkactivereq && rxlinkactiveack && !rx_run) begin
        rx_run <= 1'b1;
        n_prsp = 5'(CAP);
        n_pdat = 5'(CAP);
      end
      if (!rxlinkactivereq && rx_run) begin
        rxlinkactiveack <= 1'b0;
        rx_run <= 1'b0;
      end

      // ---- receive: responses
      rsp_opc = 7'(rxrspflit[34:30]);
      dat_opc = 7'(rxdatflit[40:37]);
      if (rxrspflitv) begin
        if (rsp_opc != 7'd0) n_prsp = n_prsp + 5'd1;
        case (rsp_opc)
          7'd7: grants[rxrspflit[61:58]] <= grants[rxrspflit[61:58]] + 4'd1;               // PCrdGrant
          7'd3: begin retry_v <= 1'b1; retry_p <= rxrspflit[61:58]; end                    // RetryAck
          7'd4, 7'd5, 7'd6: begin                                                          // Comp, CompDBIDResp, DBIDResp
            if (rsp_opc != 7'd4) begin dbid_v <= 1'b1; dbid <= rxrspflit[57:46]; dbid_src <= rxrspflit[17:11]; end
            if (rsp_opc != 7'd6) comp <= 1'b1;
          end
          default: ;
        endcase
      end
      if (rxdatflitv) begin
        if (dat_opc != 7'd0) n_pdat = n_pdat + 5'd1;
        if (dat_opc == 7'd4) begin                                                         // CompData
          for (int w = 0; w < 4; w++) rbuf[(rxdatflit[68:67] >> 1) * 4 + w] <= rxdatflit[114 + 64*w +: 64];
          beats_got <= beats_got | (2'b01 << (rxdatflit[68:67] >> 1));
        end
      end

      // ---- operation state machine
      case (state)
        S_IDLE: if (tx_run && rx_run && !deact && n_done < N_OPS && (r[0] % 100) < ISSUE_PCT) begin
          logic [7:0] kind, own_line, any_line, ns_line, half, m, wm, opl;
          lfsr <= r[7];
          kind = 8'(r[1] % 100);
          own_line = 8'(OWN_LO + (r[2] % N_OWN));
          any_line = 8'(r[3] % N_LINES);
          ns_line = 8'(N_LINES + (r[6] % 2));
          half = r[4][0] ? 8'h0F : 8'hF0;
          m = (8'(r[4] >> 8) & 8'(r[5])) & half;
          if (m == 8'd0) m = half & 8'h11;
          r_ptl <= 1'b0; r_nosnp <= 1'b0; r_is_write <= 1'b0; r_be <= 32'hFFFF_FFFF; r_id0 <= 2'd0; r_nbeats <= 2'd2;
          wm = 8'h00;
          opl = any_line;
          if (kind < 35) begin r_op <= 7'h03; end
          else if (kind < 55) begin
            r_op <= 7'h18; opl = own_line; wm = m; r_ptl <= 1'b1; r_is_write <= 1'b1; r_nbeats <= 2'd1;
            r_id0 <= (m[7:4] != 4'b0) ? 2'd2 : 2'd0;
            for (int w = 0; w < 4; w++) r_be[8*w +: 8] <= (((m[7:4] != 4'b0) ? m[4 + w] : m[w]) ? 8'hFF : 8'h00);
          end
          else if (kind < 75) begin r_op <= 7'h19; opl = own_line; wm = 8'hFF; r_is_write <= 1'b1; end
          else if (kind < 88) begin r_op <= 7'h04; opl = ns_line; r_nosnp <= 1'b1; end
          else begin r_op <= 7'h1D; opl = ns_line; wm = 8'hFF; r_nosnp <= 1'b1; r_is_write <= 1'b1; end
          r_line <= opl;
          // data words and the expected content after the write
          for (int w = 0; w < 8; w++) begin
            if (wm[w]) begin
              logic [63:0] tv;
              tv = tok + 64'(w) + 64'd1;
              if (XDATA != 0 && w == 2) tv[7:0] = 8'bx;
              r_pay[w] <= tv;
              exp_mem[opl * 8 + w] <= tv;
            end else r_pay[w] <= 64'd0;
          end
          tok <= tok + 64'd9;
          r_txn <= txn_ctr; txn_ctr <= (txn_ctr + 12'd1) & 12'h3FF;
          r_allow_retry <= 1'b1; r_pcrd <= 4'd0;
          comp <= 1'b0; dbid_v <= 1'b0; dsent <= 1'b0; retry_v <= 1'b0; beats_got <= 2'b0; dbeat <= 2'b0;
          state <= S_REQ;
        end else lfsr <= r[0];
        S_REQ: if (cr_req != 5'd0) begin
          txreq_i <= req_flit(r_op, r_txn, BASE + 48'(r_line) * 48'd64 + ((r_ptl && r_id0 == 2'd2) ? 48'h20 : 48'h0), r_ptl ? 3'd5 : 3'd6, r_allow_retry, r_pcrd, !r_nosnp);
          txreqv_i <= 1'b1; txreqflitpend <= 1'b1;
          send_req = 1'b1;
          state <= S_WAIT;
        end
        S_RETRY: if (grants[retry_p] != 4'd0) begin
          grants[retry_p] <= grants[retry_p] - 4'd1;
          r_txn <= txn_ctr; txn_ctr <= (txn_ctr + 12'd1) & 12'h3FF;
          r_allow_retry <= 1'b0; r_pcrd <= retry_p; retry_v <= 1'b0;
          state <= S_REQ;
        end
        S_WAIT: begin
          if (retry_v) state <= S_RETRY;
          else if (r_is_write && dbid_v && !dsent) begin dbeat <= 2'd0; state <= S_DATA; end
          else if (!r_is_write && beats_got == 2'b11) begin
            // both beats in: compare the lines this node owns
            logic bad;
            bad = 1'b0;
            if (r_line >= OWN_LO) begin
              for (int w = 0; w < 8; w++) if (rbuf[w] !== exp_mem[r_line*8 + w]) bad = 1'b1;
              n_checked <= n_checked + 32'd1;
              if (bad) begin
                if (!sticky_err) $display("CHI-RNI FAIL line %0d: read back does not match what this node wrote", r_line);
                sticky_err <= 1'b1;
              end
            end
            n_done <= n_done + 32'd1;
            state <= S_IDLE;
          end
          else if (r_is_write && dsent && comp && !txdatv_i && !txdatflitv) begin n_done <= n_done + 32'd1; state <= S_IDLE; end
        end
        S_DATA: if (cr_dat != 5'd0) begin
          logic [1:0] did;
          did = r_ptl ? r_id0 : (dbeat == 2'd0 ? 2'd0 : 2'd2);
          txdat_i <= dat_flit(wtgt, dbid, 12'd0, did, r_be,
                                {r_pay[(did >> 1) * 4 + 3], r_pay[(did >> 1) * 4 + 2], r_pay[(did >> 1) * 4 + 1], r_pay[(did >> 1) * 4 + 0]});
          // NonCopyBackWrData is opcode 3: dat_flit sets it
          txdatv_i <= 1'b1; txdatflitpend <= 1'b1;
          send_dat = 1'b1;
          if (dbeat + 2'd1 >= r_nbeats) begin dsent <= 1'b1; state <= S_WAIT; if (dwtf_now) dwtf_done <= 1'b1; end
          else dbeat <= dbeat + 2'd1;
        end
        default: state <= S_IDLE;
      endcase

      // ---- shutdown: when everything is done and every credit is back, return them with link flits, then drop the request
      if (n_done >= N_OPS && state == S_IDLE && tx_run && !deact && cr_req == 5'(CAP) && cr_rsp == 5'(CAP) && cr_dat == 5'(CAP)) deact <= 1'b1;
      if (deact) begin
        if (n_req != 5'd0 && !send_req && !txreqv_i) begin txreq_i <= '0; txreqv_i <= 1'b1; txreqflitpend <= 1'b1; send_req = 1'b1; end
        if (n_rsp != 5'd0 && !txrspv_i) begin txrsp_i <= '0; txrspv_i <= 1'b1; txrspflitpend <= 1'b1; send_rsp = 1'b1; end
        if (n_dat != 5'd0 && !send_dat && !txdatv_i) begin txdat_i <= '0; txdatv_i <= 1'b1; txdatflitpend <= 1'b1; send_dat = 1'b1; end
        if (cr_req == 5'd0 && cr_rsp == 5'd0 && cr_dat == 5'd0 && !txreqv_i && !txrspv_i && !txdatv_i && !txreqflitv && !txrspflitv && !txdatflitv && !send_req && !send_rsp && !send_dat) txlinkactivereq <= 1'b0;
      end
      // ---- fault: one request-channel link flit more than the credits held
      if (fault_arg == 1 && !fault_done && tx_run && n_done >= 20 && state == S_IDLE && !txreqv_i && !txreqflitv) begin
        fault_done <= 1'b1; fault_burst <= 1'b1; fault_n <= 4'(cr_req) + 4'd1;
      end
      if (fault_burst && fault_n != 4'd0 && !send_req && !txreqv_i) begin
        txreq_i <= '0; txreqv_i <= 1'b1; txreqflitpend <= 1'b1; send_req = 1'b1; fault_n <= fault_n - 4'd1;
        if (fault_n == 4'd1) fault_burst <= 1'b0;
      end
      // credit registers
      cr_req <= n_req - (send_req && n_req != 5'd0 ? 5'd1 : 5'd0);
      cr_rsp <= n_rsp - (send_rsp && n_rsp != 5'd0 ? 5'd1 : 5'd0);
      cr_dat <= n_dat - (send_dat && n_dat != 5'd0 ? 5'd1 : 5'd0);
      // credits given to the Home: one pulse per channel per cycle
      if (rx_run || (rxlinkactivereq && rxlinkactiveack)) begin
        if (n_prsp != 5'd0) begin rxrsplcrdv <= 1'b1; n_prsp = n_prsp - 5'd1; end
        if (n_pdat != 5'd0) begin rxdatlcrdv <= 1'b1; n_pdat = n_pdat - 5'd1; end
      end
      pend_rsp <= n_prsp;
      pend_dat <= n_pdat;
    end
  end
endmodule
