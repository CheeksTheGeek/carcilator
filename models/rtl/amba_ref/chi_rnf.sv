// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// CHI fully coherent Request Node (RN-F): a small write-back cache (N_LINES lines of 64 B, one state and eight 64-bit words each) on the link layer of
// IHI0050 Issue E.b chapter 14 (L-credits, FLITPEND one cycle before FLITV, LINKACTIVE handshakes, link flits returning credits at shutdown) and the flit
// formats of Tables 13-6 .. 13-9 for NodeID_Width 7, Req_Addr_Width 48, 256-bit data (REQ 135, RSP 65, SNP 96, DAT 370 bits). One transaction at a time:
//   load miss             ReadShared (0x01)      CompData (two beats) -> SC / UC / UD / SD by Resp, then CompAck
//   store to line < STORE_LINES (a whole line of fresh words)
//                         UC / UD: local store -> UD;  SC / SD: CleanUnique (0x0B), Comp -> UC / UD (UCE when a snoop took the copy meanwhile), store, CompAck;
//                         I: ReadUnique (0x07), CompData -> UC / UD, store, CompAck
//   write-back of UD / SD WriteBackFull (0x1B)   CompDBIDResp, then CopyBackWrData in two beats, the Resp and the end state taken from the state the line has
//                         when the data goes (a snoop that took the line meanwhile: CopyBackWrData_I)
//   eviction of UC / SC   Evict (0x0D): the node reports the line Invalid when it announces it (E.b Table 4-10), Comp ends it
// Snoops (SnpOnce / Shared / Clean / NotSharedDirty / CleanShared / Unique / CleanInvalid / MakeInvalid) are answered with SnpResp or SnpRespData
// (Resp = final state | PassDirty) after the own request flit has crossed the pins, in any state of the own transaction; the next state is chosen among
// the ones Tables 4-41 .. 4-45 permit. Request Retry (RetryAck, PCrdGrant, resend with AllowRetry = 0) is handled.
// The node reports every cache event on the rep_* port, one report per cycle at most, in the cycle its state changes (a test-bench observability port:
// the pin monitor turns it into the cache-state reports of the checker and the golden / single-writer scoreboard):
//   rep_kind 0 store (golden line updated for rep_mask), 1 request completion (rep_opc, rep_resp), 2 snoop (rep_opc = snoop opcode, rep_txn, rep_dat, rep_dngsd)
//   rep_from / rep_to: 0 I, 1 UC, 2 UD, 3 SC, 4 SD, 5 UCE; rep_data: the 512-bit line after the event.
// Memory line l starts with the 64-bit words 0x10000000 + 8 l + w. done: N_OPS operations finished.
// Forwarding snoops (SnpSharedFwd 0x11, SnpUniqueFwd 0x17; the other Fwd opcodes act as their non-forwarding twins): a snoop of a held line is answered by
// Direct Cache Transfer in 85 % of the cases: CompData (two beats) straight to the Requester (FwdNID / FwdTxnID, HomeNID = the Home, DBID = the snoop's TxnID,
// Resp = the state passed), then SnpRespFwded (RSP, FwdState = that state) or SnpRespDataFwded (DAT, when the dirty data or RetToSrc asks for a copy at the Home),
// the rows of E.b Tables 4-29, 4-31, 4-53, 4-54. SnpDVMOp (two parts with one TxnID) is answered with one SnpResp (Resp I) after the second part (E.b 8.1.3).
// rep_kind 3 reports a completed DVM snoop; a forwarded snoop reports rep_resp bit 3 (data forwarded) and bit 4 (dirty ownership went to the Requester)
// with rep_fnid / rep_ftxn.
// FAULT (or +RNF_FAULT=n), once after 20 operations: 1 a ReadShared answered SC is installed UC (ST-3); 2 a snoop that needs the dirty data is answered
// without it (SNP-3); 3 the second beat of a CopyBackWrData carries DataID 1 (RSP-14); 4 a CompAck is sent twice (RSP-1); 5 a forwarded CompData carries a wrong HomeNID (DCT-2); 6 the FwdState of the response to a forwarding snoop disagrees
// with the Resp of its CompData (DCT-3); 7 every SnpDVMOp is answered after its first part (DVM-3).
module chi_rnf #(
  parameter int ID = 1,
  parameter int HN_ID = 10,
  parameter int N_LINES = 8,
  parameter int STORE_LINES = 5,
  parameter int N_OPS = 2000,
  parameter int SEED = 1,
  parameter int ISSUE_PCT = 30,
  parameter int FAULT = 0,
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
  input  logic         rxsnpflitpend,
  input  logic         rxsnpflitv,
  input  logic [95:0]  rxsnpflit,
  output logic         rxsnplcrdv,
  output logic         txsactive,
  input  logic         rxsactive,
  output logic         txlinkactivereq,
  input  logic         txlinkactiveack,
  input  logic         rxlinkactivereq,
  output logic         rxlinkactiveack,
  output logic         done,
  output logic         err,
  output logic [31:0]  checked,
  output logic [31:0]  ops,
  output logic         rep_v,
  output logic [1:0]   rep_kind,
  output logic [7:0]   rep_line,
  output logic [2:0]   rep_from,
  output logic [2:0]   rep_to,
  output logic [6:0]   rep_opc,
  output logic [4:0]   rep_resp,
  output logic         rep_dat,
  output logic         rep_dngsd,
  output logic [11:0]  rep_txn,
  output logic [7:0]   rep_mask,
  output logic [511:0] rep_data,
  output logic [6:0]   rep_fnid,
  output logic [11:0]  rep_ftxn
);
  localparam int CAP = 4;
  // cache states
  localparam logic [2:0] ST_I = 3'd0, ST_UC = 3'd1, ST_UD = 3'd2, ST_SC = 3'd3, ST_SD = 3'd4, ST_UCE = 3'd5;

  typedef enum logic [3:0] {S_IDLE, S_REQ, S_WAIT, S_RETRY, S_C1, S_C2, S_ACK} state_t;
  state_t state;

  // ---- link layer
  logic [31:0] cyc;
  logic        tx_run, rx_run, rx_seen, deact;
  logic [4:0]  cr_req, cr_rsp, cr_dat;
  logic [4:0]  pend_rsp, pend_dat, pend_snp;
  // the flit chosen this cycle (internal) and the output stage that drives it one cycle later
  logic        txreqv_i, txrspv_i, txdatv_i;
  logic [134:0] txreq_i;
  logic [64:0]  txrsp_i;
  logic [369:0] txdat_i;

  // ---- cache
  logic [2:0]  cst  [0:N_LINES-1];
  logic [63:0] cdat [0:N_LINES*8-1];

  // ---- transaction
  logic [31:0] lfsr;
  logic [6:0]  r_op;
  logic [7:0]  r_line;
  logic [11:0] r_txn, txn_ctr;
  logic        r_store, r_exp_ack, r_allow_retry;
  logic [3:0]  r_pcrd;
  logic [63:0] r_pay [0:7];
  logic        comp, dbid_v, retry_v;
  logic [11:0] dbid;
  logic [2:0]  rresp;
  logic [3:0]  retry_p;
  logic [3:0]  grants [0:15];
  logic [1:0]  beats_got;
  logic [63:0] rbuf [0:7];
  logic [31:0] n_done, n_issued;
  logic [63:0] tok;
  logic        fault_done;
  int          fault_arg;

  // ---- snoop queue (depth CAP: one entry per L-credit given)
  logic [11:0] sq_txn  [0:3];
  logic [4:0]  sq_opc  [0:3];
  logic [47:0] sq_addr [0:3];
  logic        sq_dn   [0:3];
  logic        sq_rts  [0:3];
  logic [6:0]  sq_fnid [0:3];
  logic [11:0] sq_ftxn [0:3];
  logic [1:0]  sq_head, sq_tail;
  logic [2:0]  sq_cnt;

  // ---- DAT burst engine: two beats of CopyBackWrData / SnpRespData
  logic        db_act, db_n;
  logic [3:0]  db_opc;
  logic [2:0]  db_resp;
  logic [11:0] db_txn;
  logic [11:0] db_dbid;
  logic [31:0] db_be;
  logic        db_bad_id;
  logic [63:0] db_buf [0:7];
  logic [6:0]  db_tgt, db_home;
  logic [3:0]  db_fst;
  // a second burst queued behind the first (SnpRespDataFwded behind the forwarded CompData), and the RSP flit of a forwarding snoop that sends no data to the Home
  logic        db2_act;
  logic [3:0]  db2_opc;
  logic [2:0]  db2_resp;
  logic [11:0] db2_txn;
  logic [6:0]  db2_tgt, db2_home;
  logic [3:0]  db2_fst;
  logic [63:0] db2_buf [0:7];
  logic        pr_v;
  logic [11:0] pr_txn;
  logic [2:0]  pr_resp, pr_fst;
  // SnpDVMOp parts seen: per TxnID the parts (bit 0 / 1) and whether the response already went out (fault 7)
  logic        dv_v [0:7];
  logic [11:0] dv_t [0:7];
  logic [1:0]  dv_m [0:7];
  logic        dv_e [0:7];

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

  initial begin
    fault_arg = FAULT;
    if ($value$plusargs("RNF_FAULT=%d", fault_arg)) ;
  end

  assign done = (n_done >= N_OPS) && (state == S_IDLE) && !db_act && !db2_act && !pr_v;
  assign err = 1'b0;
  assign ops = n_done;
  assign txsactive = 1'b1;

  // the REQ flit (E.b Table 13-6 field order from bit 0)
  function automatic logic [134:0] req_flit(input logic [6:0] opc, input logic [11:0] txn, input logic [47:0] addr, input logic allow_retry,
                                            input logic [3:0] pcrd, input logic exp_ack);
    return {1'b0, 2'b0, exp_ack, 1'b0, 8'b0, 1'b1, 4'b0101, pcrd, 2'b0, allow_retry, 1'b0, 1'b0, addr, 3'd6, opc, 12'b0, 1'b0, 7'b0, txn,
            7'(ID), 7'(HN_ID), 4'b0};
  endfunction

  // the RSP flit (Table 13-7): CompAck (opcode 2) and SnpResp (opcode 1)
  function automatic logic [64:0] rsp_flit(input logic [4:0] opc, input logic [11:0] txn, input logic [2:0] resp);
    return {1'b0, 2'b0, 4'b0, 12'b0, 3'b0, 3'b0, resp, 2'b0, opc, txn, 7'(ID), 7'(HN_ID), 4'b0};
  endfunction

  // SnpRespFwded (opcode 9): the FwdState field
  function automatic logic [64:0] rsp_flit_f(input logic [4:0] opc, input logic [11:0] txn, input logic [2:0] resp, input logic [2:0] fst);
    return {1'b0, 2'b0, 4'b0, 12'b0, 3'b0, fst, resp, 2'b0, opc, txn, 7'(ID), 7'(HN_ID), 4'b0};
  endfunction

  // the DAT flit (Table 13-9): CopyBackWrData (2), SnpRespData (1)
  // (the DAT flit also carries CompData to the Requester of a forwarding snoop, opcode 4, and SnpRespDataFwded, opcode 6)
  function automatic logic [369:0] dat_flit(input logic [3:0] opc, input logic [11:0] txn, input logic [2:0] resp, input logic [1:0] dataid,
                                            input logic [31:0] be, input logic [255:0] data, input logic [6:0] tgt, input logic [6:0] home,
                                            input logic [3:0] fst, input logic [11:0] dbid);
    return {data, be, 1'b0, 2'b0, 8'b0, 2'b0, dataid, 2'b0, dbid, 3'b0, fst, resp, 2'b0, opc, home, txn, 7'(ID), tgt, 4'b0};
  endfunction

  // the cache-state-preserving twin of a snoop opcode (a Forwarding snoop changes the state like its non-forwarding twin, E.b 4.8.3)
  function automatic logic [4:0] snp_base(input logic [4:0] o);
    case (o)
      5'h11: return 5'h01;
      5'h12: return 5'h02;
      5'h13: return 5'h03;
      5'h14: return 5'h04;
      5'h17: return 5'h07;
      default: return o;
    endcase
  endfunction

  function automatic logic [2:0] sbits(input logic [2:0] s);
    case (s)
      ST_SC: return 3'b001;
      ST_UC, ST_UD, ST_UCE: return 3'b010;
      ST_SD: return 3'b011;
      default: return 3'b000;
    endcase
  endfunction

  function automatic logic is_dirty(input logic [2:0] s);
    return s == ST_UD || s == ST_SD;
  endfunction

  // the next state of a snoop among the ones E.b Tables 4-41 .. 4-45 permit
  function automatic logic [2:0] snp_to(input logic [4:0] opc, input logic [2:0] st, input logic dn, input logic [31:0] rnd);
    logic [2:0] c0, c1, c2, c3;
    int n;
    n = 1; c0 = ST_I; c1 = ST_I; c2 = ST_I; c3 = ST_I;
    if (st == ST_I || st == ST_UCE) begin
      n = 1;
    end else if (opc == 5'h03) begin                       // SnpOnce
      case (st)
        ST_UC: begin n = 3; c0 = ST_UC; c1 = ST_SC; c2 = ST_I; end
        ST_UD: begin n = 4; c0 = ST_UD; c1 = ST_SD; c2 = ST_SC; c3 = ST_I; end
        ST_SC: begin n = 2; c0 = ST_SC; c1 = ST_I; end
        default: begin n = 3; c0 = ST_SD; c1 = ST_SC; c2 = ST_I; end
      endcase
    end else if (opc == 5'h01 || opc == 5'h02 || opc == 5'h04) begin   // SnpShared / SnpClean / SnpNotSharedDirty
      case (st)
        ST_UC, ST_SC: begin n = 2; c0 = ST_SC; c1 = ST_I; end
        default: begin
          if (dn) begin n = 2; c0 = ST_SC; c1 = ST_I; end
          else begin n = 3; c0 = ST_SD; c1 = ST_SC; c2 = ST_I; end
        end
      endcase
    end else if (opc == 5'h08) begin                       // SnpCleanShared
      case (st)
        ST_UC, ST_UD: begin n = 3; c0 = ST_UC; c1 = ST_SC; c2 = ST_I; end
        default: begin n = 2; c0 = ST_SC; c1 = ST_I; end
      endcase
    end
    case (rnd % n)
      0: return c0;
      1: return c1;
      2: return c2;
      default: return c3;
    endcase
  endfunction

  // line image after an event, for the report port
  logic [511:0] img;

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      state <= S_IDLE;
      cyc <= 32'd0;
      tx_run <= 1'b0; rx_run <= 1'b0; rx_seen <= 1'b0; deact <= 1'b0; fault_done <= 1'b0;
      cr_req <= 5'd0; cr_rsp <= 5'd0; cr_dat <= 5'd0; pend_rsp <= 5'd0; pend_dat <= 5'd0; pend_snp <= 5'd0;
      txreqflitv <= 1'b0; txreqflitpend <= 1'b0; txreqflit <= '0; txreqv_i <= 1'b0; txreq_i <= '0;
      txrspflitv <= 1'b0; txrspflitpend <= 1'b0; txrspflit <= '0; txrspv_i <= 1'b0; txrsp_i <= '0;
      txdatflitv <= 1'b0; txdatflitpend <= 1'b0; txdatflit <= '0; txdatv_i <= 1'b0; txdat_i <= '0;
      rxrsplcrdv <= 1'b0; rxdatlcrdv <= 1'b0; rxsnplcrdv <= 1'b0;
      txlinkactivereq <= 1'b0; rxlinkactiveack <= 1'b0;
      lfsr <= 32'h2545_f491 ^ SEED ^ (ID << 8);
      txn_ctr <= 12'd0; n_done <= 32'd0; n_issued <= 32'd0; checked <= 32'd0;
      tok <= 64'h3000_0000 + (64'(ID) << 36);
      comp <= 1'b0; dbid_v <= 1'b0; retry_v <= 1'b0; beats_got <= 2'b0;
      sq_head <= 2'd0; sq_tail <= 2'd0; sq_cnt <= 3'd0;
      db_act <= 1'b0; db_n <= 1'b0; db_opc <= 4'd0; db_resp <= 3'd0; db_txn <= 12'd0; db_dbid <= 12'd0; db_be <= 32'd0; db_bad_id <= 1'b0;
      db_tgt <= 7'(HN_ID); db_home <= 7'd0; db_fst <= 4'd0; db2_act <= 1'b0; db2_opc <= 4'd0; db2_resp <= 3'd0; db2_txn <= 12'd0; db2_tgt <= 7'd0; db2_home <= 7'd0; db2_fst <= 4'd0;
      pr_v <= 1'b0; pr_txn <= 12'd0; pr_resp <= 3'd0; pr_fst <= 3'd0;
      for (int k = 0; k < 8; k++) begin dv_v[k] <= 1'b0; dv_t[k] <= 12'd0; dv_m[k] <= 2'd0; dv_e[k] <= 1'b0; end
      rep_fnid <= 7'd0; rep_ftxn <= 12'd0;
      r_op <= 7'd0; r_line <= 8'd0; r_txn <= 12'd0; r_store <= 1'b0; r_exp_ack <= 1'b0; r_allow_retry <= 1'b1; r_pcrd <= 4'd0; rresp <= 3'd0; dbid <= 12'd0;
      retry_p <= 4'd0;
      rep_v <= 1'b0; rep_kind <= 2'd0; rep_line <= 8'd0; rep_from <= 3'd0; rep_to <= 3'd0; rep_opc <= 7'd0; rep_resp <= 5'd0;
      rep_dat <= 1'b0; rep_dngsd <= 1'b0; rep_txn <= 12'd0; rep_mask <= 8'd0; rep_data <= '0;
      for (int i = 0; i < 16; i++) grants[i] <= 4'd0;
      for (int l = 0; l < N_LINES; l++) cst[l] <= ST_I;
      for (int i = 0; i < N_LINES*8; i++) cdat[i] <= 64'd0;
    end else begin : run
      logic [4:0]  n_req, n_rsp, n_dat, n_prsp, n_pdat, n_psnp;
      logic        send_req, send_rsp, send_dat;
      logic [6:0]  rsp_opc;
      logic [3:0]  dat_opc;
      logic [4:0]  snp_opc_in;
      logic [2:0]  cur, nxt, sresp, tmp_resp;
      logic        wdata, dirty_c, pd, optional, sdat, snoop_ok;
      logic [7:0]  ln;
      logic [4:0]  sopc;
      logic [31:0] rnd;
      logic [1:0]  hd;
      logic [2:0]  cnt;
      logic [63:0] nl [0:7];
      logic        bad_fault, busy, do_snoop;
      logic [4:0]  bopc;
      logic        isdvm, fwd_t, wd_home, pd_home, pd_req, dvm_resp, dvm_early;
      logic [2:0]  fstate, fresp, fs_out;
      logic [1:0]  dmask;
      int          dvi, dfree;
      cyc <= cyc + 32'd1;
      n_req = cr_req + 5'(txreqlcrdv);
      n_rsp = cr_rsp + 5'(txrsplcrdv);
      n_dat = cr_dat + 5'(txdatlcrdv);
      n_prsp = pend_rsp; n_pdat = pend_dat; n_psnp = pend_snp;
      send_req = 1'b0; send_rsp = 1'b0; send_dat = 1'b0;
      cnt = sq_cnt; hd = sq_head;
      txreqv_i <= 1'b0; txreqflitpend <= 1'b0;
      txrspv_i <= 1'b0; txrspflitpend <= 1'b0;
      txdatv_i <= 1'b0; txdatflitpend <= 1'b0;
      // output stage: the flit chosen in the previous cycle (its FLITPEND was high then)
      txreqflitv <= txreqv_i; txreqflit <= txreq_i;
      txrspflitv <= txrspv_i; txrspflit <= txrsp_i;
      txdatflitv <= txdatv_i; txdatflit <= txdat_i;
      rxrsplcrdv <= 1'b0; rxdatlcrdv <= 1'b0; rxsnplcrdv <= 1'b0;
      rep_v <= 1'b0;

      // ---- link handshakes
      if (cyc == 32'd2) txlinkactivereq <= 1'b1;
      if (txlinkactivereq && txlinkactiveack) tx_run <= 1'b1;
      if (rxlinkactivereq && !rxlinkactiveack && !rx_run) rxlinkactiveack <= 1'b1;
      if (rxlinkactivereq && rxlinkactiveack && !rx_run) begin
        rx_run <= 1'b1; rx_seen <= 1'b1;
        n_prsp = 5'(CAP); n_pdat = 5'(CAP); n_psnp = 5'(CAP);
      end
      if (!rxlinkactivereq && rx_run) begin
        rxlinkactiveack <= 1'b0;
        rx_run <= 1'b0;
      end

      // ---- receive responses
      rsp_opc = 7'(rxrspflit[34:30]);
      dat_opc = rxdatflit[40:37];
      if (rxrspflitv) begin
        if (rsp_opc != 7'd0) n_prsp = n_prsp + 5'd1;
        case (rsp_opc)
          7'd7: grants[rxrspflit[61:58]] <= grants[rxrspflit[61:58]] + 4'd1;               // PCrdGrant
          7'd3: begin retry_v <= 1'b1; retry_p <= rxrspflit[61:58]; end                    // RetryAck
          7'd4, 7'd5: begin                                                                // Comp, CompDBIDResp
            if (rsp_opc == 7'd5) dbid_v <= 1'b1;
            dbid <= rxrspflit[57:46];
            rresp <= rxrspflit[39:37];
            comp <= 1'b1;
          end
          default: ;
        endcase
      end
      if (rxdatflitv) begin
        if (dat_opc != 4'd0) n_pdat = n_pdat + 5'd1;
        if (dat_opc == 4'd4) begin                                                         // CompData
          for (int w = 0; w < 4; w++) rbuf[(rxdatflit[68:67] >> 1) * 4 + w] <= rxdatflit[114 + 64*w +: 64];
          beats_got <= beats_got | (2'b01 << (rxdatflit[68:67] >> 1));
          rresp <= rxdatflit[45:43];
          dbid <= rxdatflit[64:53];
        end
      end
      // ---- receive snoops into the queue
      snp_opc_in = rxsnpflit[46:42];
      if (rxsnpflitv && snp_opc_in != 5'd0) begin
        sq_txn[sq_tail]  <= rxsnpflit[22:11];
        sq_opc[sq_tail]  <= snp_opc_in;
        sq_addr[sq_tail] <= {rxsnpflit[91:47], 3'b000};
        sq_dn[sq_tail]   <= rxsnpflit[93];
        sq_rts[sq_tail]  <= rxsnpflit[94];
        sq_fnid[sq_tail] <= rxsnpflit[29:23];
        sq_ftxn[sq_tail] <= rxsnpflit[41:30];
        sq_tail <= sq_tail + 2'd1;
        cnt = cnt + 3'd1;
      end

      // ---- DAT burst engine (CopyBackWrData / SnpRespData)
      if (db_act && cr_dat != 5'd0) begin
        logic [1:0] did;
        did = db_n ? 2'd2 : 2'd0;
        if (db_bad_id && db_n) did = 2'd1;
        txdat_i <= dat_flit(db_opc, db_txn, db_resp, did, db_be,
                            {db_buf[(did[1]) * 4 + 3], db_buf[(did[1]) * 4 + 2], db_buf[(did[1]) * 4 + 1], db_buf[(did[1]) * 4 + 0]},
                            db_tgt, db_home, db_fst, db_dbid);
        txdatv_i <= 1'b1; txdatflitpend <= 1'b1;
        send_dat = 1'b1;
        if (db_n) begin
          if (db2_act) begin
            // the queued burst follows without a gap
            db_opc <= db2_opc; db_resp <= db2_resp; db_txn <= db2_txn; db_dbid <= 12'd0; db_be <= 32'hFFFF_FFFF; db_bad_id <= 1'b0;
            db_tgt <= db2_tgt; db_home <= db2_home; db_fst <= db2_fst;
            for (int w = 0; w < 8; w++) db_buf[w] <= db2_buf[w];
            db2_act <= 1'b0;
          end else db_act <= 1'b0;
        end
        db_n <= ~db_n;
      end

      // ---- snoop processing: one snoop per cycle, once the own request flit has left the pins; not in the cycles that complete a transaction
      busy = 1'b0; snoop_ok = 1'b0;
      ln = 8'd0; sopc = 5'd0; rnd = r[3];
      isdvm = 1'b0; fwd_t = 1'b0; wd_home = 1'b0; pd_home = 1'b0; pd_req = 1'b0; dvm_resp = 1'b0; dvm_early = 1'b0;
      fstate = 3'b000; fresp = 3'b000; fs_out = 3'b000; dmask = 2'b00; dvi = -1; dfree = -1; bopc = 5'd0;
      if (sq_cnt != 3'd0 && !txreqv_i && !txreqflitv && (state == S_IDLE || state == S_WAIT) && tx_run && rx_run) begin
        logic [47:0] a;
        a = sq_addr[hd];
        sopc = sq_opc[hd];
        isdvm = (sopc == 5'h0D);
        bopc = snp_base(sopc);
        ln = isdvm ? 8'd0 : 8'((a - BASE) >> 6);
        cur = cst[ln];
        nxt = snp_to(bopc, cur, sq_dn[hd], r[4]);
        dirty_c = is_dirty(cur);
        pd = dirty_c && !is_dirty(nxt) && bopc != 5'h0A;
        wdata = dirty_c && bopc != 5'h0A;
        optional = !dirty_c && (cur == ST_UC || cur == ST_SC) && bopc != 5'h0A && bopc != 5'h09 && bopc != 5'h08 && ((r[5] % 100) < 60 || (cur == ST_SC && sq_rts[hd]));
        sdat = wdata || optional;
        sresp = sbits(nxt) | (pd ? 3'b100 : 3'b000);
        bad_fault = (fault_arg == 2) && !fault_done && n_done >= 20 && wdata;
        if (bad_fault) begin sdat = 1'b0; nxt = ST_I; sresp = 3'b000; end
        // Direct Cache Transfer: the rows of E.b Tables 4-53 / 4-54 (the same choices as wishbone-free chi_nodes.rs rn_snoop)
        fwd_t = !isdvm && (sopc == 5'h11 || sopc == 5'h17) && (cur == ST_UC || cur == ST_SC || cur == ST_UD || cur == ST_SD) && ((r[6] % 100) < 85);
        if (fwd_t) begin
          if (sopc == 5'h17) begin
            fstate = dirty_c ? 3'b110 : 3'b010; pd_home = 1'b0; pd_req = dirty_c; wd_home = 1'b0;
          end else if (!dirty_c || nxt == ST_SD) begin
            fstate = 3'b001; pd_home = 1'b0; pd_req = 1'b0; wd_home = sq_rts[hd];
          end else if ((r[7] % 100) < 50) begin
            fstate = 3'b001; pd_home = 1'b1; pd_req = 1'b0; wd_home = 1'b1;
          end else begin
            fstate = 3'b111; pd_home = 1'b0; pd_req = 1'b1; wd_home = sq_rts[hd];
          end
          fresp = sbits(nxt) | (pd_home ? 3'b100 : 3'b000);
          fs_out = fstate;
          if (fault_arg == 6 && !fault_done && n_done >= 20) fs_out = fstate ^ 3'b011;
        end
        // SnpDVMOp: one response after both parts
        if (isdvm) begin
          for (int k = 0; k < 8; k++) begin
            if (dv_v[k] && dv_t[k] == sq_txn[hd]) dvi = k;
            if (!dv_v[k] && dfree < 0) dfree = k;
          end
          dmask = ((dvi >= 0) ? dv_m[dvi] : 2'b00) | (a[3] ? 2'b10 : 2'b01);
          dvm_early = (fault_arg == 7) && n_done >= 20 && dvi < 0 && dmask != 2'b11;   // every SnpDVMOp from then on: the second part usually has not arrived yet
          dvm_resp = ((dmask == 2'b11) && !(dvi >= 0 && dv_e[dvi])) || dvm_early;
        end
        if (isdvm)      snoop_ok = dvm_resp ? (cr_rsp != 5'd0 && state != S_ACK && !pr_v) : 1'b1;
        else if (fwd_t) snoop_ok = !db_act && !db2_act && !pr_v && cr_dat != 5'd0;
        else            snoop_ok = sdat ? (!db_act && !db2_act && !pr_v && cr_dat != 5'd0) : (cr_rsp != 5'd0 && state != S_ACK && !pr_v);
      end
      // ---- the state machine
      case (state)
        S_IDLE: begin
          if (snoop_ok) begin
            // process the snoop (below)
          end else if (tx_run && rx_run && !deact && n_issued < N_OPS && (r[0] % 100) < ISSUE_PCT && sq_cnt == 3'd0 && !db_act) begin
            logic [7:0] kind, line, any_line;
            logic [2:0] st;
            busy = 1'b1;
            lfsr <= r[7];
            kind = 8'(r[1] % 100);
            any_line = 8'(r[2] % N_LINES);
            line = any_line;
            st = cst[line];
            r_line <= line;
            r_txn <= txn_ctr; txn_ctr <= (txn_ctr + 12'd1) & 12'h3FF;
            r_allow_retry <= 1'b1; r_pcrd <= 4'd0; r_store <= 1'b0; r_exp_ack <= 1'b0;
            comp <= 1'b0; dbid_v <= 1'b0; retry_v <= 1'b0; beats_got <= 2'b0;
            for (int w = 0; w < 8; w++) r_pay[w] <= tok + 64'(w) + 64'd1;
            if (kind < 38 || (line >= STORE_LINES && kind < 74)) begin
              // load
              if (st != ST_I && st != ST_UCE) begin n_done <= n_done + 32'd1; n_issued <= n_issued + 32'd1; checked <= checked + 32'd1; end
              else begin r_op <= 7'h01; r_exp_ack <= 1'b1; n_issued <= n_issued + 32'd1; state <= S_REQ; end
            end else if (kind < 74) begin
              // store of a whole line
              tok <= tok + 64'd9;
              if (st == ST_UC || st == ST_UD) begin
                for (int w = 0; w < 8; w++) cdat[line * 8 + w] <= tok + 64'(w) + 64'd1;
                cst[line] <= ST_UD;
                rep_v <= 1'b1; rep_kind <= 2'd0; rep_line <= line; rep_from <= st; rep_to <= ST_UD; rep_opc <= 7'd0; rep_resp <= 5'd0; rep_dat <= 1'b0;
                rep_dngsd <= 1'b0; rep_txn <= 12'd0; rep_mask <= 8'hFF;
                for (int w = 0; w < 8; w++) img[64*w +: 64] = tok + 64'(w) + 64'd1;
                rep_data <= img;
                n_done <= n_done + 32'd1; n_issued <= n_issued + 32'd1;
              end else begin
                r_store <= 1'b1; r_exp_ack <= 1'b1; n_issued <= n_issued + 32'd1;
                r_op <= (st == ST_SC || st == ST_SD) ? 7'h0B : 7'h07;
                state <= S_REQ;
              end
            end else if (kind < 92 && st != ST_I) begin
              if (st == ST_UD || st == ST_SD) begin
                r_op <= 7'h1B; n_issued <= n_issued + 32'd1; state <= S_REQ;
              end else begin
                // Evict: the node reports the line Invalid when it announces the eviction
                r_op <= 7'h0D; n_issued <= n_issued + 32'd1; state <= S_REQ;
                cst[line] <= ST_I;
                rep_v <= 1'b1; rep_kind <= 2'd1; rep_line <= line; rep_from <= st; rep_to <= ST_I; rep_opc <= 7'h0D; rep_resp <= 5'd0; rep_dat <= 1'b0;
                rep_dngsd <= 1'b0; rep_txn <= 12'd0; rep_mask <= 8'd0;
                for (int w = 0; w < 8; w++) img[64*w +: 64] = cdat[line * 8 + w];
                rep_data <= img;
              end
            end else begin
              // a load of a line not held, or a hit
              if (st != ST_I) begin n_done <= n_done + 32'd1; n_issued <= n_issued + 32'd1; end
              else begin r_op <= 7'h01; r_exp_ack <= 1'b1; n_issued <= n_issued + 32'd1; state <= S_REQ; end
            end
          end else lfsr <= r[0];
        end
        S_REQ: if (cr_req != 5'd0) begin
          txreq_i <= req_flit(r_op, r_txn, BASE + 48'(r_line) * 48'd64, r_allow_retry, r_pcrd, r_exp_ack);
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
          if (retry_v) begin busy = 1'b1; state <= S_RETRY; end
          else if ((r_op == 7'h01 || r_op == 7'h07) && beats_got == 2'b11) begin busy = 1'b1; state <= S_C1; end
          else if (r_op == 7'h0B && comp) begin busy = 1'b1; state <= S_C1; end
          else if (r_op == 7'h0D && comp) begin busy = 1'b1; n_done <= n_done + 32'd1; state <= S_IDLE; end
          else if (r_op == 7'h1B && comp && dbid_v && !db_act) begin
            logic [2:0] c2, rs;
            busy = 1'b1;
            // CompDBIDResp: send the line (or CopyBackWrData_I when a snoop took it) and end Invalid
            c2 = cst[r_line];
            case (c2)
              ST_UD: rs = 3'b110;
              ST_SD: rs = 3'b111;
              ST_SC: rs = 3'b001;
              ST_UC: rs = 3'b010;
              default: rs = 3'b000;
            endcase
            for (int w = 0; w < 8; w++) db_buf[w] <= (rs == 3'b000) ? 64'd0 : cdat[r_line * 8 + w];
            db_act <= 1'b1; db_n <= 1'b0; db_opc <= 4'd2; db_resp <= rs; db_txn <= dbid; db_be <= (rs == 3'b000) ? 32'd0 : 32'hFFFF_FFFF;
            db_tgt <= 7'(HN_ID); db_home <= 7'd0; db_fst <= 4'd0; db_dbid <= 12'd0;
            db_bad_id <= (fault_arg == 3) && !fault_done && n_done >= 20;
            if (fault_arg == 3 && !fault_done && n_done >= 20) fault_done <= 1'b1;
            if (c2 != ST_I) begin
              cst[r_line] <= ST_I;
              rep_v <= 1'b1; rep_kind <= 2'd1; rep_line <= r_line; rep_from <= c2; rep_to <= ST_I; rep_opc <= r_op; rep_resp <= 5'(rs); rep_dat <= 1'b0;
              rep_dngsd <= 1'b0; rep_txn <= 12'd0; rep_mask <= 8'd0;
              for (int w = 0; w < 8; w++) img[64*w +: 64] = cdat[r_line * 8 + w];
              rep_data <= img;
            end
            n_done <= n_done + 32'd1;
            state <= S_IDLE;
          end
        end
        S_C1: begin
          // completion of a read or CleanUnique: install the line, report, then store (when the operation wanted ownership) and acknowledge
          logic [2:0] e;
          busy = 1'b1;
          cur = cst[r_line];
          if (r_op == 7'h0B) begin
            e = (cur == ST_I) ? ST_UCE : (is_dirty(cur) ? ST_UD : ST_UC);
            for (int w = 0; w < 8; w++) img[64*w +: 64] = (cur == ST_I) ? 64'd0 : cdat[r_line * 8 + w];
          end else begin
            case (rresp)
              3'b001: e = ST_SC;
              3'b010: e = ST_UC;
              3'b110: e = ST_UD;
              3'b111: e = ST_SD;
              default: e = ST_I;
            endcase
            if (r_op == 7'h01 && rresp == 3'b001 && fault_arg == 1 && !fault_done && n_done >= 20) begin e = ST_UC; fault_done <= 1'b1; end
            for (int w = 0; w < 8; w++) img[64*w +: 64] = rbuf[w];
          end
          for (int w = 0; w < 8; w++) cdat[r_line * 8 + w] <= img[64*w +: 64];
          cst[r_line] <= e;
          rep_v <= 1'b1; rep_kind <= 2'd1; rep_line <= r_line; rep_from <= cur; rep_to <= e; rep_opc <= r_op; rep_resp <= 5'(rresp); rep_dat <= 1'b0;
          rep_dngsd <= 1'b0; rep_txn <= 12'd0; rep_mask <= 8'd0;
          rep_data <= img;
          if (r_store) state <= S_C2;
          else begin n_done <= n_done + 32'd1; checked <= checked + 32'd1; state <= S_ACK; end
        end
        S_C2: begin
          // the store of the whole line
          busy = 1'b1;
          cur = cst[r_line];
          for (int w = 0; w < 8; w++) begin cdat[r_line * 8 + w] <= r_pay[w]; img[64*w +: 64] = r_pay[w]; end
          cst[r_line] <= ST_UD;
          tok <= tok + 64'd9;
          rep_v <= 1'b1; rep_kind <= 2'd0; rep_line <= r_line; rep_from <= cur; rep_to <= ST_UD; rep_opc <= 7'd0; rep_resp <= 5'd0; rep_dat <= 1'b0;
          rep_dngsd <= 1'b0; rep_txn <= 12'd0; rep_mask <= 8'hFF;
          rep_data <= img;
          n_done <= n_done + 32'd1;
          state <= S_ACK;
        end
        S_ACK: if (cr_rsp != 5'd0) begin
          busy = 1'b1;
          txrsp_i <= rsp_flit(5'd2, dbid, 3'b000);
          txrspv_i <= 1'b1; txrspflitpend <= 1'b1;
          send_rsp = 1'b1;
          if (fault_arg == 4 && !fault_done && n_done >= 20 && r_store) fault_done <= 1'b1;   // the CompAck goes out twice: the repeat below
          state <= (fault_arg == 4 && !fault_done && n_done >= 20 && r_store) ? S_ACK : S_IDLE;
        end
        default: state <= S_IDLE;
      endcase

      // ---- the snoop answer (only when the machine did not use the report port or the response channel this cycle)
      do_snoop = snoop_ok && !busy;
      if (do_snoop) begin
        // the report of this snoop; the response and the state change
        logic [2:0] cur2;
        cur2 = cst[ln];
        sq_head <= sq_head + 2'd1;
        cnt = cnt - 3'd1;
        n_psnp = n_psnp + 5'd1;
        if (isdvm) begin
          // a part of a SnpDVMOp: remember it; after the second part (or the first, fault 7) one SnpResp with Resp I
          if (dvm_resp) begin
            txrsp_i <= rsp_flit(5'd1, sq_txn[hd], 3'b000);
            txrspv_i <= 1'b1; txrspflitpend <= 1'b1;
            send_rsp = 1'b1;
            if (dvm_early) begin
              dv_v[dfree] <= 1'b1; dv_t[dfree] <= sq_txn[hd]; dv_m[dfree] <= dmask; dv_e[dfree] <= 1'b1;
            end else if (dvi >= 0) begin
              dv_v[dvi] <= 1'b0; dv_e[dvi] <= 1'b0;
            end
            rep_v <= 1'b1; rep_kind <= 2'd3; rep_line <= 8'd0; rep_from <= 3'd0; rep_to <= 3'd0; rep_opc <= 7'(sopc); rep_resp <= 5'd0; rep_dat <= 1'b0;
            rep_dngsd <= 1'b0; rep_txn <= sq_txn[hd]; rep_mask <= 8'd0; rep_data <= '0; rep_fnid <= 7'd0; rep_ftxn <= 12'd0;
          end else if (dvi >= 0) begin
            // the second part of an answered-early snoop: dropped
            dv_v[dvi] <= 1'b0; dv_e[dvi] <= 1'b0;
          end else begin
            dv_v[dfree] <= 1'b1; dv_t[dfree] <= sq_txn[hd]; dv_m[dfree] <= dmask; dv_e[dfree] <= 1'b0;
          end
        end else begin
          cst[ln] <= nxt;
          if (fwd_t) begin
            // CompData to the Requester (two beats), then the response to the Home
            for (int w = 0; w < 8; w++) db_buf[w] <= cdat[ln * 8 + w];
            db_act <= 1'b1; db_n <= 1'b0; db_opc <= 4'd4; db_resp <= fstate; db_txn <= sq_ftxn[hd]; db_dbid <= sq_txn[hd]; db_be <= 32'hFFFF_FFFF; db_bad_id <= 1'b0;
            db_tgt <= sq_fnid[hd]; db_home <= 7'(HN_ID); db_fst <= 4'd0;
            if (fault_arg == 5 && !fault_done && n_done >= 20) begin db_home <= 7'(HN_ID + 1); fault_done <= 1'b1; end
            if (fault_arg == 6 && !fault_done && n_done >= 20) fault_done <= 1'b1;
            if (wd_home) begin
              for (int w = 0; w < 8; w++) db2_buf[w] <= cdat[ln * 8 + w];
              db2_act <= 1'b1; db2_opc <= 4'd6; db2_resp <= fresp; db2_txn <= sq_txn[hd]; db2_tgt <= 7'(HN_ID); db2_home <= 7'd0; db2_fst <= {1'b0, fs_out};
            end else begin
              pr_v <= 1'b1; pr_txn <= sq_txn[hd]; pr_resp <= fresp; pr_fst <= fs_out;
            end
          end else if (sdat) begin
            for (int w = 0; w < 8; w++) db_buf[w] <= cdat[ln * 8 + w];
            db_act <= 1'b1; db_n <= 1'b0; db_opc <= 4'd1; db_resp <= sresp; db_txn <= sq_txn[hd]; db_be <= 32'hFFFF_FFFF; db_bad_id <= 1'b0;
            db_tgt <= 7'(HN_ID); db_home <= 7'd0; db_fst <= 4'd0; db_dbid <= 12'd0;
          end else begin
            txrsp_i <= rsp_flit(5'd1, sq_txn[hd], sresp);
            txrspv_i <= 1'b1; txrspflitpend <= 1'b1;
            send_rsp = 1'b1;
          end
          if (bad_fault) fault_done <= 1'b1;
          rep_v <= 1'b1; rep_kind <= 2'd2; rep_line <= ln; rep_from <= cur2; rep_to <= nxt; rep_opc <= 7'(sopc);
          rep_resp <= fwd_t ? {pd_req, 1'b1, fresp} : {2'b00, sresp};
          rep_dat <= fwd_t ? wd_home : sdat;
          rep_dngsd <= sq_dn[hd]; rep_txn <= sq_txn[hd]; rep_mask <= 8'd0; rep_fnid <= sq_fnid[hd]; rep_ftxn <= sq_ftxn[hd];
          for (int w = 0; w < 8; w++) img[64*w +: 64] = cdat[ln * 8 + w];
          rep_data <= img;
        end
      end
      // the SnpRespFwded of a forwarding snoop that sent no data to the Home goes out after its CompData left
      if (pr_v && !db_act && !db2_act && cr_rsp != 5'd0 && !send_rsp && state != S_ACK) begin
        txrsp_i <= rsp_flit_f(5'h9, pr_txn, pr_resp, pr_fst);
        txrspv_i <= 1'b1; txrspflitpend <= 1'b1;
        send_rsp = 1'b1;
        pr_v <= 1'b0;
      end
      sq_cnt <= cnt;

      // ---- shutdown: once the whole system is done and the Home has closed its direction (no snoop can come any more), return every credit with
      // link flits, then drop the request
      if (n_done >= N_OPS && state == S_IDLE && !db_act && !db2_act && !pr_v && tx_run && rx_seen && !rx_run && !rxlinkactivereq && !deact) deact <= 1'b1;
      if (deact) begin
        if (n_req != 5'd0 && !send_req && !txreqv_i) begin txreq_i <= '0; txreqv_i <= 1'b1; txreqflitpend <= 1'b1; send_req = 1'b1; end
        if (n_rsp != 5'd0 && !send_rsp && !txrspv_i) begin txrsp_i <= '0; txrspv_i <= 1'b1; txrspflitpend <= 1'b1; send_rsp = 1'b1; end
        if (n_dat != 5'd0 && !send_dat && !txdatv_i) begin txdat_i <= '0; txdatv_i <= 1'b1; txdatflitpend <= 1'b1; send_dat = 1'b1; end
        if (cr_req == 5'd0 && cr_rsp == 5'd0 && cr_dat == 5'd0 && !txreqv_i && !txrspv_i && !txdatv_i && !txreqflitv && !txrspflitv && !txdatflitv &&
            !send_req && !send_rsp && !send_dat) txlinkactivereq <= 1'b0;
      end
      // credit registers
      cr_req <= n_req - (send_req && n_req != 5'd0 ? 5'd1 : 5'd0);
      cr_rsp <= n_rsp - (send_rsp && n_rsp != 5'd0 ? 5'd1 : 5'd0);
      cr_dat <= n_dat - (send_dat && n_dat != 5'd0 ? 5'd1 : 5'd0);
      // credits given to the Home: one pulse per channel per cycle
      if (rx_run || (rxlinkactivereq && rxlinkactiveack)) begin
        if (n_prsp != 5'd0) begin rxrsplcrdv <= 1'b1; n_prsp = n_prsp - 5'd1; end
        if (n_pdat != 5'd0) begin rxdatlcrdv <= 1'b1; n_pdat = n_pdat - 5'd1; end
        if (n_psnp != 5'd0) begin rxsnplcrdv <= 1'b1; n_psnp = n_psnp - 5'd1; end
      end
      pend_rsp <= n_prsp;
      pend_dat <= n_pdat;
      pend_snp <= n_psnp;
    end
  end
endmodule
