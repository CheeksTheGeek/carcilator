// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Self-contained testbench for pcie4_ref_ep. Plays the roles of the block's CQ/CC/RQ/RC interfaces, a host
// memory + root-complex completion responder (out-of-order across tags, random split sizes) and the MSI path.
// Packet building/parsing here is written independently of the DUT (straight from PG213 3.1 / 3.2).
// Parameters: AXI_W (64/128/256/512), ADDR_MODE (0 = Dword-aligned CQ/CC, 1 = Address-aligned), CQ_ST / RC_ST / RC_4
// (straddled CQ at 512, straddled RC at 256/512, RC 512 four-TLP mode: the DUT parameters CQ_STRADDLE / RC_STRADDLE / RC_4TLP).
// With a straddle option the CQ / RC inputs are a continuous stream (tkeep all ones, tlast 0) packed by st_pack() below
// (greedy placement of up to 2 / 4 TLPs per beat, the rules of crates/pcie4-axis/STRADDLE.md S4-S9, S11).
`timescale 1ns/1ps

module tb_pcie4_ref_ep;
  parameter int AXI_W = 64;
  parameter int ADDR_MODE = 0;
  parameter int BP = 1;                 // 1: random backpressure / gaps, 0: none
  parameter int USE_SEQ = 0;            // 1: DUT waits for the pcie_rq_seq_num echo before the MSI (echo is always driven)
  parameter int CQ_ST = 0;              // 1: straddled CQ stream (512 bits only)
  parameter int RC_ST = 0;              // 1: straddled RC stream (256 or 512 bits)
  parameter int RC_4  = 0;              // 1: RC 512 four-TLP mode (else two TLPs per beat)
  parameter int RQ_ADDR = 0;            // 1: RQ/RC address-aligned (ADDR_MODE is the CQ/CC pair; the pairs are set separately)
  parameter int CC_ST = 0;              // 1: straddled CC output (512 bits only): the DUT packs TLPs into shared beats
  parameter int RQ_ST = 0;              // 1: straddled RQ output (512 bits only)
  localparam int DPB = AXI_W / 32;
  localparam int HB3 = (3 + DPB - 1) / DPB;   // beats holding a 12-byte descriptor
  localparam int HB4 = (4 + DPB - 1) / DPB;   // beats holding a 16-byte descriptor
  localparam bit W512 = (AXI_W == 512);
  localparam int CQ_TU = W512 ? 183 : 88;
  localparam int CC_TU = W512 ? 81 : 33;
  localparam int RQ_TU = W512 ? 137 : 62;
  localparam int RC_TU = W512 ? 161 : 75;
  localparam int MAXDW = 320;
  localparam int NPK   = 64;
  localparam int OFFM  = W512 ? 4 : DPB;          // address-aligned payload offsets are taken modulo this many dwords
  localparam int MSIX_NV = 16;
  localparam int TBL_OFF = 'hE000;
  localparam int PBA_OFF = 'hF800;
  // first payload dword of an address-aligned packet with `hd` descriptor dwords and the payload's address dword `adw`:
  // below 512 bits in the beat after the descriptor, at 512 bits (128-bit address-aligned) in the same beat after sub-beat 0
  function automatic int ps_addr(input int hd, input int adw);
    begin
      if (W512) ps_addr = 4 + (adw % 4);
      else      ps_addr = ((hd + DPB - 1) / DPB) * DPB + (adw % DPB);
    end
  endfunction
  localparam logic [63:0] HBASE = 64'h0000_0002_0000_0000;

  logic clk = 1'b0;
  logic rst = 1'b1;
  always #2 clk = ~clk;

  initial begin
    #40_000_000;
    $display("TB RESULT: FAIL (timeout)");
    $finish;
  end

  // ---------------- DUT ----------------
  logic [AXI_W-1:0]    cq_tdata = '0;
  logic [AXI_W/32-1:0] cq_tkeep = '0;
  logic                cq_tlast = 1'b0, cq_tvalid = 1'b0, cq_tready;
  logic [CQ_TU-1:0]    cq_tuser = '0;
  logic [AXI_W-1:0]    cc_tdata;
  logic [AXI_W/32-1:0] cc_tkeep;
  logic                cc_tlast, cc_tvalid;
  logic [3:0]          cc_tready = 4'hF;
  logic [CC_TU-1:0]    cc_tuser;
  logic [AXI_W-1:0]    rq_tdata;
  logic [AXI_W/32-1:0] rq_tkeep;
  logic                rq_tlast, rq_tvalid;
  logic [3:0]          rq_tready = 4'hF;
  logic [RQ_TU-1:0]    rq_tuser;
  logic [AXI_W-1:0]    rc_tdata = '0;
  logic [AXI_W/32-1:0] rc_tkeep = '0;
  logic                rc_tlast = 1'b0, rc_tvalid = 1'b0, rc_tready;
  logic [RC_TU-1:0]    rc_tuser = '0;
  logic [1:0]          cfg_mps = 2'd0;
  logic [2:0]          cfg_mrrs = 3'd0;
  logic [31:0]         msi_int;
  logic                msi_sent = 1'b0, msi_fail = 1'b0;
  logic [1:0]          np_req;
  logic [5:0]          seq_n0 = 6'h0;
  logic                seq_v0 = 1'b0;

  logic        msix_en_r = 1'b0, msix_mask_r = 1'b0;
  logic        msix_int_w;
  logic [63:0] msix_addr_w;
  logic [31:0] msix_data_w;
  pcie4_ref_ep #(.AXI_W(AXI_W), .ALIGN(ADDR_MODE ? "ADDRESS" : "DWORD"), .RQ_ALIGN(RQ_ADDR ? "ADDRESS" : "DWORD"),
                 .USE_SEQ_NUM(USE_SEQ != 0), .CQ_STRADDLE(CQ_ST != 0), .CC_STRADDLE(CC_ST != 0), .RQ_STRADDLE(RQ_ST != 0),
                 .RC_STRADDLE(RC_ST != 0), .RC_4TLP(RC_4 != 0), .MSIX_NV(MSIX_NV), .MSIX_TBL_OFF(TBL_OFF),
                 .MSIX_PBA_OFF(PBA_OFF)) dut (
    .user_clk(clk), .user_reset(rst), .user_lnk_up(1'b1),
    .m_axis_cq_tdata(cq_tdata), .m_axis_cq_tkeep(cq_tkeep), .m_axis_cq_tlast(cq_tlast),
    .m_axis_cq_tready(cq_tready), .m_axis_cq_tuser(cq_tuser), .m_axis_cq_tvalid(cq_tvalid),
    .s_axis_cc_tdata(cc_tdata), .s_axis_cc_tkeep(cc_tkeep), .s_axis_cc_tlast(cc_tlast),
    .s_axis_cc_tready(cc_tready), .s_axis_cc_tuser(cc_tuser), .s_axis_cc_tvalid(cc_tvalid),
    .s_axis_rq_tdata(rq_tdata), .s_axis_rq_tkeep(rq_tkeep), .s_axis_rq_tlast(rq_tlast),
    .s_axis_rq_tready(rq_tready), .s_axis_rq_tuser(rq_tuser), .s_axis_rq_tvalid(rq_tvalid),
    .m_axis_rc_tdata(rc_tdata), .m_axis_rc_tkeep(rc_tkeep), .m_axis_rc_tlast(rc_tlast),
    .m_axis_rc_tready(rc_tready), .m_axis_rc_tuser(rc_tuser), .m_axis_rc_tvalid(rc_tvalid),
    .pcie_rq_seq_num0(seq_n0), .pcie_rq_seq_num_vld0(seq_v0), .pcie_rq_seq_num1(6'h0), .pcie_rq_seq_num_vld1(1'b0),
    .pcie_rq_tag0(8'h0), .pcie_rq_tag1(8'h0), .pcie_rq_tag_av(4'hF), .pcie_rq_tag_vld0(1'b0), .pcie_rq_tag_vld1(1'b0),
    .pcie_tfc_nph_av(4'hF), .pcie_tfc_npd_av(4'hF), .pcie_cq_np_req(np_req), .pcie_cq_np_req_count(6'h0),
    .cfg_max_payload(cfg_mps), .cfg_max_read_req(cfg_mrrs),
    .cfg_interrupt_msi_enable(4'h1), .cfg_interrupt_msi_mmenable(12'h0), .cfg_interrupt_msi_mask_update(1'b0),
    .cfg_interrupt_msi_data(32'h0), .cfg_interrupt_msi_select(), .cfg_interrupt_msi_int(msi_int),
    .cfg_interrupt_msi_pending_status(), .cfg_interrupt_msi_pending_status_data_enable(),
    .cfg_interrupt_msi_pending_status_function_num(), .cfg_interrupt_msi_sent(msi_sent),
    .cfg_interrupt_msi_fail(msi_fail), .cfg_interrupt_msi_attr(), .cfg_interrupt_msi_tph_present(),
    .cfg_interrupt_msi_tph_type(), .cfg_interrupt_msi_tph_st_tag(), .cfg_interrupt_msi_function_number(),
    .cfg_interrupt_int(), .cfg_interrupt_pending(), .cfg_interrupt_sent(1'b0), .cfg_flr_in_process(4'h0), .cfg_flr_done(),
    .cfg_interrupt_msix_enable({3'b000, msix_en_r}), .cfg_interrupt_msix_mask({3'b000, msix_mask_r}),
    .cfg_interrupt_msix_address(msix_addr_w), .cfg_interrupt_msix_data(msix_data_w), .cfg_interrupt_msix_int(msix_int_w),
    .cfg_dsn()
  );

  // ---------------- bookkeeping ----------------
  int errors = 0;
  int checks = 0;
  task automatic fail(input string msg);
    begin
      errors++;
      if (errors <= 20) $display("CHECK FAIL @%0t: %s", $time, msg);
    end
  endtask
  task automatic chk(input bit cond, input string msg);
    begin
      checks++;
      if (!cond) fail(msg);
    end
  endtask

  // deterministic xorshift (the generator is the same in every simulator; the draw order is shared by several
  // processes, so check counts can differ slightly between simulators)
  logic [31:0] xs = 32'h2545F491;
  function automatic logic [31:0] rnd();
    begin
      xs = xs ^ (xs << 13);
      xs = xs ^ (xs >> 17);
      xs = xs ^ (xs << 5);
      rnd = xs;
    end
  endfunction
  function automatic int rndr(input int lo, input int hi);   // inclusive
    logic [31:0] r;
    begin
      r = rnd();
      rndr = lo + int'(r % 32'(hi - lo + 1));
    end
  endfunction

  // ---------------- backpressure on CC / RQ ----------------
  logic [31:0] bp_r1, bp_r2;
  always @(posedge clk) begin
    if (BP != 0) begin
      bp_r1 = rnd();
      bp_r2 = rnd();
      cc_tready <= {4{bp_r1[3]}} | {4{bp_r1[7]}};
      rq_tready <= {4{bp_r2[2]}} | {4{bp_r2[9]}};
    end
  end

  // ---------------- CC monitor ----------------
  logic [31:0] ccp [0:NPK*MAXDW-1];
  int          ccp_n [0:NPK-1];
  int          cc_npk = 0;
  int          cc_cur = 0;
  bit          cc_inpkt = 1'b0;
  bit          cc_prev_stall = 1'b0;
  bit          cc_open = 1'b0;          // straddled stream: a TLP is open (started, not yet ended)
  int          cc_two_start = 0, cc_two_end = 0;   // straddle coverage: beats with two starts / two ends
  logic [AXI_W-1:0] cc_prev_data;
  logic [AXI_W/32-1:0] cc_prev_keep;
  logic        cc_prev_last;
  logic [CC_TU-1:0] cc_prev_user;
  // one beat of a straddled CC stream (crates/pcie4-axis/STRADDLE.md S2-S7): decode the markers, rebuild the TLPs, check them
  task automatic cc_strad_beat();
    logic [1:0] sop, eop, sp0, sp1;
    logic [3:0] ep0, ep1;
    int ps0, ps1, pe0, pe1, ns, ne, si, ei;
    begin
      sop = cc_tuser[1:0]; sp0 = cc_tuser[3:2]; sp1 = cc_tuser[5:4];
      eop = cc_tuser[7:6]; ep0 = cc_tuser[11:8]; ep1 = cc_tuser[15:12];
      ns = (sop[0] ? 1 : 0) + (sop[1] ? 1 : 0);
      ne = (eop[0] ? 1 : 0) + (eop[1] ? 1 : 0);
      chk(sop != 2'b10 && eop != 2'b10, "CC strad: is_sop / is_eop not thermometer coded");
      chk(cc_tkeep == {(AXI_W/32){1'b1}} && cc_tlast === 1'b0, "CC strad: tkeep must be all ones and tlast 0");
      chk(cc_tuser[16] === 1'b0, "CC strad: discontinue driven");
      chk(sp0 == 2'b00 || sp0 == 2'b10, "CC strad: is_sop0_ptr not lane 0 / 32");
      chk(ns < 2 || (sp0 == 2'b00 && sp1 == 2'b10), "CC strad: two starts must be lanes 0 and 32");
      chk(ns == 2 || sp1 == 2'b00, "CC strad: is_sop1_ptr driven without a second start");
      chk(ne == 2 || ep1 == 4'h0, "CC strad: is_eop1_ptr driven without a second end");
      chk(ne < 2 || (ep1 > ep0 && ep1 >= 4'd10), "CC strad: second end pointer");
      ps0 = 4 * int'(sp0); ps1 = 4 * int'(sp1); pe0 = int'(ep0); pe1 = int'(ep1);
      // S6: a TLP starting at lane 32 needs the previous TLP to end in this beat at dword <= 7
      if (ns >= 1 && ps0 == 8) chk(ne >= 1 && pe0 <= 7, "CC strad: upper-half start not behind a TLP ending in the lower half");
      if (ns == 2)             chk(ne >= 1 && pe0 <= 7, "CC strad: second start not behind a TLP ending in the lower half");
      si = 0; ei = 0;
      for (int pos = 0; pos < 16; pos++) begin
        if (si < ns && pos == ((si == 0) ? ps0 : ps1)) begin
          chk(!cc_open, "CC strad: a start while a TLP is open");
          cc_open = 1'b1; cc_cur = 0; si++;
        end
        if (cc_open) begin
          ccp[cc_npk*MAXDW + cc_cur] = cc_tdata[pos*32 +: 32];
          cc_cur++;
        end else begin
          chk(cc_tdata[pos*32 +: 32] === 32'h0, "CC strad: a dword outside every TLP is not null");
        end
        if (ei < ne && pos == ((ei == 0) ? pe0 : pe1)) begin
          chk(cc_open, "CC strad: an end with no open TLP");
          ccp_n[cc_npk] = cc_cur; cc_npk++; cc_cur = 0; cc_open = 1'b0; ei++;
        end
      end
      chk(si == ns && ei == ne, "CC strad: start / end markers do not match the stream");
      if (ns == 2) cc_two_start++;
      if (ne == 2) cc_two_end++;
    end
  endtask
  always @(posedge clk) begin
    if (!rst) begin
      if (cc_inpkt && !cc_tvalid) fail("CC: tvalid dropped inside a packet");
      if (cc_prev_stall && cc_tvalid) begin
        if (cc_tdata !== cc_prev_data || cc_tkeep !== cc_prev_keep || cc_tlast !== cc_prev_last || cc_tuser !== cc_prev_user)
          fail("CC: payload changed while tready low");
      end
      if (cc_prev_stall && !cc_tvalid) fail("CC: tvalid dropped while tready low");
      cc_prev_stall <= cc_tvalid && !(&cc_tready);
      cc_prev_data <= cc_tdata; cc_prev_keep <= cc_tkeep; cc_prev_last <= cc_tlast; cc_prev_user <= cc_tuser;
      if (cc_tvalid && (&cc_tready)) begin
        if (^cc_tdata === 1'bx || ^cc_tkeep === 1'bx || ^cc_tuser === 1'bx) fail("CC: X on bus");
        if (CC_ST != 0 && W512) begin
          cc_strad_beat();
        end else begin
          if ((cc_tkeep & (cc_tkeep + 1'b1)) != 0) fail("CC: tkeep not contiguous");
          if (!cc_tlast && cc_tkeep != {(AXI_W/32){1'b1}}) fail("CC: tkeep not full in a non-last beat");
          if (cc_tkeep[0] !== 1'b1) fail("CC: tkeep[0] clear");
          if (W512) begin   // not straddled: no second start / end, no second pointers
            if (cc_tuser[1] !== 1'b0 || cc_tuser[5:4] !== 2'b00) fail("CC: second start field driven");
            if (cc_tuser[7] !== 1'b0 || cc_tuser[15:12] !== 4'h0) fail("CC: second end field driven");
          end
          for (int i = 0; i < DPB; i++) begin
            if (cc_tkeep[i]) begin
              ccp[cc_npk*MAXDW + cc_cur] = cc_tdata[i*32 +: 32];
              cc_cur++;
            end
          end
          if (cc_tlast) begin
            ccp_n[cc_npk] = cc_cur;
            cc_npk++;
            cc_cur = 0;
            cc_inpkt <= 1'b0;
          end else begin
            cc_inpkt <= 1'b1;
          end
        end
      end
    end
  end

  // ---------------- host memory, RQ monitor, RC responder ----------------
  logic [7:0] hmem [0:65535];
  int  rq_wr_pkts = 0, rq_rd_pkts = 0, rq_max_wr_bytes = 0, rq_max_rd_bytes = 0;
  logic [31:0] rqp [0:MAXDW-1];
  int          rq_cur = 0;
  bit          rq_inpkt = 1'b0;
  bit          rq_prev_stall = 1'b0;
  logic [AXI_W-1:0] rq_prev_data;
  logic [AXI_W/32-1:0] rq_prev_keep;
  logic        rq_prev_last;
  logic [RQ_TU-1:0] rq_prev_user;
  logic [3:0]  rq_fbe_f, rq_lbe_f;
  logic [5:0]  rq_seq_f;
  int          rq_off_f = 0;          // address-aligned: addr_offset of the packet
  bit          rq_open = 1'b0;        // straddled stream: a TLP is open
  int          rq_two_start = 0, rq_two_end = 0;
  int          wr_seq_exp = 0;        // expected seq_num of the next write-back chunk (reset per DMA run)
  int          seq_cd = 0;
  logic [5:0]  seq_pend;
  int          seq_echo_cnt = 0;
  int          rq_beat_no = 0;

  // outstanding read requests (the responder's work list)
  localparam int NOUT = 64;
  bit          o_v   [0:NOUT-1];
  logic [63:0] o_addr[0:NOUT-1];
  int          o_tot [0:NOUT-1];    // dwords
  int          o_pos [0:NOUT-1];    // dwords already completed
  int          o_tag [0:NOUT-1];
  int          o_cnt = 0;
  bit          tag_out [0:255];
  int          inject_ur_at = -1;    // 0-based index of the read request to answer with UR, -1 = none
  int          rd_req_seen = 0;
  int          comp_cnt_pkts = 0;

  task automatic rq_packet_done();
    logic [63:0] addr;
    int          ndw, typ, tag;
    int          slot;
    int          nkept, ps_rq;
    begin
      nkept = rq_cur;
      addr = {rqp[1], rqp[0][31:2], 2'b00};
      // address-aligned RQ: the payload starts after the descriptor's beat(s) / sub-beat at the offset addr_offset (the DUT drives
      // the host address dword modulo OFFM); Dword-aligned: right after the descriptor
      ps_rq = (RQ_ADDR != 0 && rqp[2][14:11] == 4'd1) ? ps_addr(4, rq_off_f) : 4;
      ndw  = int'(rqp[2][10:0]);
      typ  = int'(rqp[2][14:11]);
      tag  = int'(rqp[3][7:0]);
      if (typ == 0) begin
        rq_rd_pkts++;
        chk(nkept == 4, "RQ: memory read request must be a 4-dword packet");
        chk(rq_off_f == 0, "RQ: addr_offset of a read (no payload) must be 0");
        chk(addr[63:0] >= HBASE && addr + 64'(ndw*4) <= HBASE + 64'h10000, "RQ: read address outside host window");
        chk(ndw*4 + int'(addr[11:0]) <= 4096, "RQ: read crosses a 4 KiB boundary");
        chk(ndw*4 <= (128 << cfg_mrrs), "RQ: read larger than max_read_req");
        if (ndw*4 > rq_max_rd_bytes) rq_max_rd_bytes = ndw*4;
        chk(tag < 32, "RQ: client tag out of the 32-entry pool");
        chk(!tag_out[tag], "RQ: tag reused while outstanding");
        tag_out[tag] = 1'b1;
        chk((ndw == 1) ? (rq_lbe_f == 4'h0) : (rq_lbe_f == 4'hF), "RQ: read last_be");
        chk(rq_fbe_f == 4'hF, "RQ: read first_be");
        slot = -1;
        for (int k = 0; k < NOUT; k++) if (!o_v[k] && slot < 0) slot = k;
        if (slot < 0) fail("TB: responder list full");
        else begin
          o_v[slot] = 1'b1; o_addr[slot] = addr; o_tot[slot] = ndw; o_pos[slot] = 0; o_tag[slot] = tag;
          o_cnt++;
        end
        rd_req_seen++;
      end else if (typ == 1) begin
        rq_wr_pkts++;
        chk(nkept == ps_rq + ndw, "RQ: memory write packet length");
        if (RQ_ADDR != 0) chk(rq_off_f == (int'(addr[31:2]) % OFFM), "RQ: addr_offset = address dword modulo the beat");
        chk(addr >= HBASE && addr + 64'(ndw*4) <= HBASE + 64'h10000, "RQ: write address outside host window");
        chk(ndw*4 + int'(addr[11:0]) <= 4096, "RQ: write crosses a 4 KiB boundary");
        chk(ndw*4 <= (128 << cfg_mps), "RQ: write larger than max_payload");
        if (ndw*4 > rq_max_wr_bytes) rq_max_wr_bytes = ndw*4;
        chk(rq_fbe_f == 4'hF, "RQ: write first_be");
        chk(int'(rq_seq_f) == (wr_seq_exp % 64), "RQ: write seq_num = chunk index");
        wr_seq_exp++;
        seq_pend = rq_seq_f;
        seq_cd = 6;                    // echo the sequence number a few cycles after the packet
        for (int k = 0; k < ndw; k++)
          for (int b = 0; b < 4; b++)
            hmem[int'(addr - HBASE) + k*4 + b] = rqp[ps_rq + k][b*8 +: 8];
      end else begin
        fail("RQ: unexpected request type");
      end
    end
  endtask

  // one beat of a straddled RQ stream: as cc_strad_beat, with the per-start byte enables and sequence numbers
  task automatic rq_strad_beat();
    logic [1:0] sop, eop, sp0, sp1;
    logic [3:0] ep0, ep1;
    logic [7:0] fb, lb;
    int ps0, ps1, pe0, pe1, ns, ne, si, ei;
    begin
      sop = rq_tuser[21:20]; sp0 = rq_tuser[23:22]; sp1 = rq_tuser[25:24];
      eop = rq_tuser[27:26]; ep0 = rq_tuser[31:28]; ep1 = rq_tuser[35:32];
      fb = rq_tuser[7:0]; lb = rq_tuser[15:8];
      ns = (sop[0] ? 1 : 0) + (sop[1] ? 1 : 0);
      ne = (eop[0] ? 1 : 0) + (eop[1] ? 1 : 0);
      chk(sop != 2'b10 && eop != 2'b10, "RQ strad: is_sop / is_eop not thermometer coded");
      chk(rq_tkeep == {(AXI_W/32){1'b1}} && rq_tlast === 1'b0, "RQ strad: tkeep must be all ones and tlast 0");
      chk(rq_tuser[19:16] == 4'h0 && rq_tuser[36] === 1'b0, "RQ strad: addr_offset / discontinue must be 0");
      chk(sp0 == 2'b00 || sp0 == 2'b10, "RQ strad: is_sop0_ptr not lane 0 / 32");
      chk(ns < 2 || (sp0 == 2'b00 && sp1 == 2'b10), "RQ strad: two starts must be lanes 0 and 32");
      chk(ns == 2 || sp1 == 2'b00, "RQ strad: is_sop1_ptr driven without a second start");
      chk(ne == 2 || ep1 == 4'h0, "RQ strad: is_eop1_ptr driven without a second end");
      chk(ne < 2 || (ep1 > ep0 && ep1 >= 4'd10), "RQ strad: second end pointer");
      chk(ns == 2 || (fb[7:4] == 4'h0 && lb[7:4] == 4'h0 && rq_tuser[72:67] == 6'h0), "RQ strad: second-start fields driven without a second start");
      ps0 = 4 * int'(sp0); ps1 = 4 * int'(sp1); pe0 = int'(ep0); pe1 = int'(ep1);
      if (ns >= 1 && ps0 == 8) chk(ne >= 1 && pe0 <= 7, "RQ strad: upper-half start not behind a TLP ending in the lower half");
      if (ns == 2)             chk(ne >= 1 && pe0 <= 7, "RQ strad: second start not behind a TLP ending in the lower half");
      si = 0; ei = 0;
      for (int pos = 0; pos < 16; pos++) begin
        if (si < ns && pos == ((si == 0) ? ps0 : ps1)) begin
          chk(!rq_open, "RQ strad: a start while a TLP is open");
          rq_open = 1'b1; rq_cur = 0;
          rq_fbe_f = (si == 0) ? fb[3:0] : fb[7:4];
          rq_lbe_f = (si == 0) ? lb[3:0] : lb[7:4];
          rq_seq_f = (si == 0) ? rq_tuser[66:61] : rq_tuser[72:67];
          rq_off_f = 0;
          si++;
        end
        if (rq_open) begin
          rqp[rq_cur] = rq_tdata[pos*32 +: 32];
          rq_cur++;
        end else begin
          chk(rq_tdata[pos*32 +: 32] === 32'h0, "RQ strad: a dword outside every TLP is not null");
        end
        if (ei < ne && pos == ((ei == 0) ? pe0 : pe1)) begin
          chk(rq_open, "RQ strad: an end with no open TLP");
          rq_packet_done();
          rq_cur = 0; rq_open = 1'b0; ei++;
        end
      end
      chk(si == ns && ei == ne, "RQ strad: start / end markers do not match the stream");
      if (ns == 2) rq_two_start++;
      if (ne == 2) rq_two_end++;
    end
  endtask
  always @(posedge clk) begin
    if (!rst) begin
      if (rq_inpkt && !rq_tvalid) fail("RQ: tvalid dropped inside a packet");
      if (rq_prev_stall && rq_tvalid) begin
        if (rq_tdata !== rq_prev_data || rq_tkeep !== rq_prev_keep || rq_tlast !== rq_prev_last || rq_tuser !== rq_prev_user)
          fail("RQ: payload changed while tready low");
      end
      if (rq_prev_stall && !rq_tvalid) fail("RQ: tvalid dropped while tready low");
      rq_prev_stall <= rq_tvalid && !(&rq_tready);
      rq_prev_data <= rq_tdata; rq_prev_keep <= rq_tkeep; rq_prev_last <= rq_tlast; rq_prev_user <= rq_tuser;
      if (rq_tvalid && (&rq_tready)) begin
        if (^rq_tdata === 1'bx || ^rq_tkeep === 1'bx || ^rq_tuser === 1'bx) fail("RQ: X on bus");
        if (RQ_ST != 0 && W512) begin
          rq_strad_beat();
        end else begin
          if ((rq_tkeep & (rq_tkeep + 1'b1)) != 0) fail("RQ: tkeep not contiguous");
          if (!rq_tlast && rq_tkeep != {(AXI_W/32){1'b1}}) fail("RQ: tkeep not full in a non-last beat");
          if (W512) begin   // not straddled: no second start / end, no second-TLP be / pointers
            if (rq_tuser[21] !== 1'b0 || rq_tuser[25:24] !== 2'b00) fail("RQ: second start field driven");
            if (rq_tuser[27] !== 1'b0 || rq_tuser[35:32] !== 4'h0) fail("RQ: second end field driven");
            if (rq_tuser[7:4] !== 4'h0 || rq_tuser[15:12] !== 4'h0) fail("RQ: second-TLP byte enables driven");
          end
          if (rq_beat_no == 0) begin
            rq_seq_f = W512 ? rq_tuser[66:61] : {rq_tuser[61:60], rq_tuser[27:24]};
            rq_fbe_f = rq_tuser[3:0];
            rq_lbe_f = W512 ? rq_tuser[11:8] : rq_tuser[7:4];
            rq_off_f = W512 ? int'(rq_tuser[19:16]) : int'(rq_tuser[10:8]);
            if (W512) chk(rq_tuser[21:20] == 2'b01, "RQ: is_sop on first beat (512)");
            if (RQ_ADDR == 0) chk(rq_off_f == 0, "RQ: addr_offset must be 0 in Dword-aligned mode");
            else              chk(rq_off_f < OFFM, "RQ: addr_offset out of range");
          end
          for (int i = 0; i < DPB; i++) begin
            if (rq_tkeep[i]) begin
              rqp[rq_cur] = rq_tdata[i*32 +: 32];
              rq_cur++;
            end
          end
          rq_beat_no++;
          if (rq_tlast) begin
            rq_packet_done();
            rq_cur = 0;
            rq_beat_no = 0;
            rq_inpkt <= 1'b0;
          end else begin
            rq_inpkt <= 1'b1;
          end
        end
      end
    end
  end

  logic [31:0] pay [0:1023];
  // ---------------- straddled stream packer (CQ at 512, RC at 256/512) ----------------
  // A queue of whole TLPs (dword arrays) is placed greedily: each TLP starts at the first start granule at or after the end of
  // the previous one where the per-beat rules still hold (STRADDLE.md S4-S6, S9, S11), then the beats are driven with tkeep all
  // ones, tlast 0 and the start/end markers in tuser. kind 0 = CQ 512 (granule 8 dwords, 2 TLPs), 1 = RC 512 (granule 4, 2 or
  // 4 TLPs), 2 = RC 256 (granule 4, 2 TLPs). Dwords outside any TLP are driven 0.
  localparam int NQMAX = 8;
  localparam int SBMAX = 160;
  logic [31:0] q_dw   [0:NQMAX*MAXDW-1];
  logic [127:0] q_desc [0:NQMAX-1];
  logic [3:0]  q_fb   [0:NQMAX-1];
  logic [3:0]  q_lb   [0:NQMAX-1];
  int          q_n    [0:NQMAX-1];       // TLP length in dwords
  int          q_pn   [0:NQMAX-1];       // payload dwords (CQ)
  int          nq = 0;
  logic [31:0] sdw    [0:SBMAX*16-1];
  int          b_ns   [0:SBMAX-1];
  int          b_ne   [0:SBMAX-1];
  int          b_sp   [0:SBMAX*4-1];
  int          b_ep   [0:SBMAX*4-1];
  logic [3:0]  b_fb   [0:SBMAX*2-1];
  logic [3:0]  b_lb   [0:SBMAX*2-1];
  int          st_nb  = 0;
  bit          q_disc [0:NQMAX-1];        // CQ: this TLP is discontinued (discontinue on its last beat)
  bit          b_dis  [0:SBMAX-1];        // beat carries `discontinue` (the TLP that ends last in it is discontinued)
  bit          enq_disc = 1'b0;           // the next TLP queued / sent is discontinued (consumed by st_enq / cq_send_ns)
  initial for (int i = 0; i < SBMAX; i++) b_dis[i] = 1'b0;
  bit          st_lock = 1'b0;           // the queue and beat arrays are shared by the CQ driver and the RC responder: one owner at a time
  bit          cq_own  = 1'b0;           // the CQ driver holds the lock (from its first st_enq to the end of cq_flush)
  task automatic st_acquire();
    begin
      while (st_lock) @(posedge clk);
      st_lock = 1'b1;
    end
  endtask
  int          cv_ns2 [0:2];
  int          cv_ns3 [0:2];
  int          cv_ns4 [0:2];
  int          cv_lh  [0:2];            // a TLP starts in the same beat in which an earlier TLP ends (lower half end, upper half start)
  int          cv_cont[0:2];            // ... and that earlier TLP began in a previous beat
  initial begin
    for (int i = 0; i < 3; i++) begin cv_ns2[i] = 0; cv_ns3[i] = 0; cv_ns4[i] = 0; cv_lh[i] = 0; cv_cont[i] = 0; end
    for (int i = 0; i < SBMAX; i++) begin b_ns[i] = 0; b_ne[i] = 0; end
    for (int i = 0; i < SBMAX*16; i++) sdw[i] = 32'h0;
  end

  task automatic st_pack(input int kind);
    int dpb, gr, maxs, e, ps_, s, b, pos, endb, ok, n, prev_endb;
    begin
      prev_endb = -1;
      dpb  = (kind == 2) ? 8 : 16;
      gr   = (kind == 0) ? 8 : 4;
      maxs = (kind == 1 && RC_4 != 0) ? 4 : 2;
      e = -1; ps_ = -1000;
      for (int k = 0; k < nq; k++) begin
        n = q_n[k];
        s = ((e + gr) / gr) * gr;
        ok = 0;
        while (!ok) begin
          ok = 1;
          b = s / dpb; pos = s % dpb; endb = (s + n - 1) / dpb;
          if (b_ns[b] >= maxs) ok = 0;
          if (b_ne[endb] >= maxs) ok = 0;
          if (kind == 0 && pos != 0 && !(e >= 0 && e / dpb == b)) ok = 0;            // S6
          if (kind == 0 && q_disc[k] && b_ns[b] >= 1) ok = 0;                        // S14: a discontinued TLP is never the second start
          if (kind == 0 && k > 0 && q_disc[k-1] && b <= prev_endb) ok = 0;           // S14: nothing starts in the beat where it ended
          if (kind == 2 && pos != 0) begin                                          // S9
            if (!(e >= 0 && e / dpb == b)) ok = 0;
            else if (ps_ / dpb != b && endb == b) ok = 0;
          end
          if (!ok) s = s + gr;
        end
        b = s / dpb; pos = s % dpb; endb = (s + n - 1) / dpb;
        if (kind == 0) begin
          b_fb[b*2 + b_ns[b]] = q_fb[k];
          b_lb[b*2 + b_ns[b]] = q_lb[k];
        end
        b_sp[b*4 + b_ns[b]] = pos;
        b_ns[b]++;
        b_ep[endb*4 + b_ne[endb]] = (s + n - 1) % dpb;
        b_ne[endb]++;
        for (int i = 0; i < n; i++) sdw[s + i] = q_dw[k*MAXDW + i];
        if (b_ns[b] == 2) cv_ns2[kind]++;
        if (b_ns[b] == 3) cv_ns3[kind]++;
        if (b_ns[b] == 4) cv_ns4[kind]++;
        if (e >= 0 && e / dpb == b) begin
          cv_lh[kind]++;
          if (ps_ / dpb != b) cv_cont[kind]++;
        end
        if (kind == 0 && q_disc[k]) b_dis[endb] = 1'b1;
        prev_endb = endb;
        e = s + n - 1; ps_ = s;
      end
      st_nb = e / dpb + 1;
    end
  endtask

  task automatic st_clear();
    begin
      for (int i = 0; i < st_nb; i++) begin b_ns[i] = 0; b_ne[i] = 0; b_dis[i] = 1'b0; end
      for (int i = 0; i < st_nb*16; i++) sdw[i] = 32'h0;
      st_nb = 0; nq = 0;
      st_lock = 1'b0;
    end
  endtask

  task automatic st_enq(input logic [127:0] desc, input int ndesc, input int pn, input logic [3:0] fbe, input logic [3:0] lbe);
    begin
      if (!cq_own) begin st_acquire(); cq_own = 1'b1; end
      q_desc[nq] = desc; q_fb[nq] = fbe; q_lb[nq] = lbe; q_pn[nq] = pn; q_n[nq] = ndesc + pn;
      q_disc[nq] = enq_disc; enq_disc = 1'b0;
      for (int i = 0; i < ndesc; i++) q_dw[nq*MAXDW + i] = desc[i*32 +: 32];
      for (int i = 0; i < pn; i++) q_dw[nq*MAXDW + ndesc + i] = pay[i];
      nq++;
    end
  endtask

  // RC driver: DWORD-aligned completion packet = 3-dword descriptor then payload
  logic [31:0] rcs [0:MAXDW-1];
  // straddled RC: rc_send only queues the completion; rc_flush packs and drives the queue as one stream
  task automatic rc_flush();
    int dpb_, kind;
    logic [RC_TU-1:0] tu;
    begin
      kind = W512 ? 1 : 2;
      dpb_ = DPB;
      if (nq > 0) begin
        st_pack(kind);
        for (int b = 0; b < st_nb; b++) begin
          rc_tdata <= '0;
          rc_tkeep <= {(AXI_W/32){1'b1}};
          for (int i = 0; i < dpb_; i++) rc_tdata[i*32 +: 32] <= sdw[b*dpb_ + i];
          tu = '0;
          if (W512) begin
            for (int j = 0; j < b_ns[b]; j++) begin
              tu[64 + j] = 1'b1;
              tu[68 + 2*j +: 2] = 2'(b_sp[b*4 + j] / 4);
            end
            for (int j = 0; j < b_ne[b]; j++) begin
              tu[76 + j] = 1'b1;
              tu[80 + 4*j +: 4] = 4'(b_ep[b*4 + j]);
            end
          end else begin
            if (b_ns[b] >= 1) tu[32] = 1'b1;
            if (b_ns[b] == 2) tu[33] = 1'b1;
            if (b_ne[b] >= 1) tu[34 +: 4] = {3'(b_ep[b*4]), 1'b1};
            if (b_ne[b] == 2) tu[38 +: 4] = {3'(b_ep[b*4 + 1]), 1'b1};
          end
          rc_tuser <= tu;
          rc_tlast <= 1'b0;
          rc_tvalid <= 1'b1;
          do @(posedge clk); while (!rc_tready);
        end
        rc_tvalid <= 1'b0;
        rc_tuser <= '0;
        st_clear();
        if (BP != 0) repeat (rndr(0, 3)) @(posedge clk);
      end else st_lock = 1'b0;
    end
  endtask

  task automatic rc_send(input logic [95:0] desc, input int ndw, input int src_off);
    int total, nb, ps_rc;
    begin
      // address-aligned RC: payload after the descriptor's beat / sub-beat at the offset of the lower address dword
      ps_rc = (RQ_ADDR != 0 && ndw > 0) ? ps_addr(3, int'(desc[11:2])) : 3;
      total = ps_rc + ndw;
      for (int i = 0; i < ps_rc; i++) rcs[i] = 32'h0;
      for (int i = 0; i < 3; i++) rcs[i] = desc[i*32 +: 32];
      for (int i = 0; i < ndw; i++)
        for (int b = 0; b < 4; b++)
          rcs[ps_rc + i][b*8 +: 8] = hmem[src_off + i*4 + b];
      if (RC_ST != 0) begin
        for (int i = 0; i < total; i++) q_dw[nq*MAXDW + i] = rcs[i];
        q_disc[nq] = 1'b0;
        q_n[nq] = total;
        nq++;
        total = 0;                         // nothing to drive now: rc_flush does it
      end
      nb = (total + DPB - 1) / DPB;
      for (int b = 0; b < nb; b++) begin
        rc_tdata <= '0;
        rc_tkeep <= '0;
        for (int i = 0; i < DPB; i++) begin
          if (b*DPB + i < total) begin
            rc_tdata[i*32 +: 32] <= rcs[b*DPB + i];
            rc_tkeep[i] <= 1'b1;
          end
        end
        rc_tlast <= (b == nb - 1);
        rc_tuser <= '0;
        rc_tvalid <= 1'b1;
        do @(posedge clk); while (!rc_tready);
      end
      if (RC_ST == 0) begin
        rc_tvalid <= 1'b0;
        rc_tlast <= 1'b0;
        if (BP != 0) repeat (rndr(0, 3)) @(posedge clk);
      end
    end
  endtask

  bit resp_en = 1'b0;
  int resp_maxdw = 24;
  bit resp_tiny = 1'b0;                 // straddle: this batch uses 1-dword completions only (4 TLPs fit a 512-bit beat)
  task automatic resp_one();
    int pick, seen, k, nth, ndw, rem_dw, lowaddr;
    logic [63:0] a;
    logic [95:0] d;
    begin
      nth  = rndr(0, o_cnt - 1);
      seen = 0; pick = -1;
      for (k = 0; k < NOUT; k++) begin
        if (o_v[k]) begin
          if (seen == nth) pick = k;
          seen++;
        end
      end
      // UR injection: answer the inj'th read request (by arrival order of tag allocation) with UR
      if (inject_ur_at >= 0 && o_tag[pick] == inject_ur_at) begin
        d = '0;
        d[11:0] = o_addr[pick][11:0] + 12'(o_pos[pick]*4);
        d[15:12] = 4'b0010;                    // error code: request ended with UR/CA/CRS
        d[28:16] = 13'(4);
        d[30] = 1'b1;                          // request completed
        d[45:43] = 3'b001;                     // UR
        d[63:48] = 16'h0000;
        d[71:64] = 8'(o_tag[pick]);
        rc_send(d, 0, 0);
        o_v[pick] = 1'b0; o_cnt--; tag_out[o_tag[pick]] = 1'b0;
      end else begin
        rem_dw = o_tot[pick] - o_pos[pick];
        ndw = rndr(1, resp_maxdw);
        if (RC_ST != 0 && resp_tiny) ndw = 1;
        else if (RC_ST != 0 && rndr(0, 1) == 0) ndw = rndr(1, 4);
        if (ndw > rem_dw) ndw = rem_dw;
        a = o_addr[pick] + 64'(o_pos[pick] * 4);
        d = '0;
        d[11:0]  = a[11:0];
        d[28:16] = 13'(rem_dw * 4);
        d[30]    = (ndw == rem_dw);
        d[31:0]  = {1'b0, (ndw == rem_dw), 1'b0, 13'(rem_dw * 4), 4'h0, 12'(a[11:0])};
        d[63:32] = {16'h0000, 1'b0, 1'b0, 1'b0, 3'b000, 11'(ndw)};   // reqid, poison=0, status=SC, dword count
        d[95:64] = {24'h0, 8'(o_tag[pick])};
        rc_send(d, ndw, int'(a - HBASE));
        comp_cnt_pkts++;
        o_pos[pick] += ndw;
        if (o_pos[pick] == o_tot[pick]) begin
          o_v[pick] = 1'b0; o_cnt--; tag_out[o_tag[pick]] = 1'b0;
        end
      end
    end
  endtask

  initial begin
    for (int i = 0; i < NOUT; i++) begin o_v[i] = 1'b0; o_pos[i] = 0; o_tot[i] = 0; o_tag[i] = 0; o_addr[i] = '0; end
    for (int i = 0; i < 256; i++) tag_out[i] = 1'b0;
    forever begin
      @(posedge clk);
      if (resp_en && o_cnt > 0 && !rst) begin
        if (RC_ST != 0) begin
          int nb_;
          nb_ = rndr(1, 4);
          resp_tiny = (rndr(0, 3) == 0);
          if (resp_tiny) nb_ = 4;
          st_acquire();
          for (int g = 0; g < nb_; g++) if (o_cnt > 0) resp_one();
          rc_flush();
        end else begin
          resp_one();
        end
      end
    end
  end

  // pcie_rq_seq_num echo
  always @(posedge clk) begin
    seq_v0 <= 1'b0;
    if (seq_cd > 0) begin
      seq_cd--;
      if (seq_cd == 0) begin
        seq_v0 <= 1'b1;
        seq_n0 <= seq_pend;
        seq_echo_cnt++;
      end
    end
  end

  // ---------------- MSI model ----------------
  int msi_attempts = 0;
  int msi_ok = 0;
  bit msi_fail_next = 1'b0;
  logic msi_prev = 1'b0;
  int  msi_cd = 0;
  // MSI-X: each rising edge of cfg_interrupt_msix_int is one message, answered `sent` (or `fail` while msix_fail_cnt > 0) 5 cycles
  // later on the same cfg_interrupt_msi_sent / _fail ports (the shell core answers MSI and MSI-X on them)
  logic msix_prev = 1'b0;
  int   msix_msgs = 0, msix_cd = 0, msix_fail_cnt = 0;
  logic [63:0] msix_last_addr = '0;
  logic [31:0] msix_last_data = '0;
  always @(posedge clk) begin
    msi_sent <= 1'b0;
    msi_fail <= 1'b0;
    if (!rst) begin
      if (^msi_int === 1'bx) fail("MSI: X on cfg_interrupt_msi_int");
      if (msi_int[31:1] != 0) fail("MSI: more than vector 0 raised");
      if (msi_int[0] && !msi_prev) begin
        msi_attempts++;
        msi_cd = 5;
      end else if (msi_cd > 0) begin
        msi_cd--;
        if (msi_cd == 0) begin
          if (msi_fail_next) begin msi_fail <= 1'b1; msi_fail_next = 1'b0; end
          else begin msi_sent <= 1'b1; msi_ok++; end
        end
      end
      if (^msix_int_w === 1'bx) fail("MSI-X: X on cfg_interrupt_msix_int");
      if (msix_int_w && !msix_prev) begin
        msix_msgs++; msix_last_addr = msix_addr_w; msix_last_data = msix_data_w;
        msix_cd = 5;
      end else if (msix_cd > 0) begin
        msix_cd--;
        if (msix_cd == 0) begin
          if (msix_fail_cnt > 0) begin msix_fail_cnt--; msi_fail <= 1'b1; end
          else msi_sent <= 1'b1;
        end
      end
      msix_prev <= msix_int_w;
      msi_prev <= msi_int[0];
    end
  end

  // ---------------- CQ driver ----------------
  logic [31:0] cqs [0:MAXDW-1];
  // straddled CQ stream: cq_flush packs and drives the queued TLPs; without CQ straddle it sends them one by one
  task automatic cq_flush();
    logic [CQ_TU-1:0] tu;
    begin
      if (nq > 0) begin
        if (CQ_ST != 0) begin
          st_pack(0);
          for (int b = 0; b < st_nb; b++) begin
            cq_tdata <= '0;
            cq_tkeep <= {(AXI_W/32){1'b1}};
            for (int i = 0; i < DPB; i++) cq_tdata[i*32 +: 32] <= sdw[b*DPB + i];
            tu = '0;
            tu[96] = b_dis[b];
            for (int j = 0; j < b_ns[b]; j++) begin
              tu[4*j +: 4]     = b_fb[b*2 + j];
              tu[8 + 4*j +: 4] = b_lb[b*2 + j];
              tu[80 + j]       = 1'b1;
              tu[82 + 2*j +: 2] = 2'(b_sp[b*4 + j] / 4);
            end
            for (int j = 0; j < b_ne[b]; j++) begin
              tu[86 + j]       = 1'b1;
              tu[88 + 4*j +: 4] = 4'(b_ep[b*4 + j]);
            end
            cq_tuser <= tu;
            cq_tlast <= 1'b0;
            cq_tvalid <= 1'b1;
            do @(posedge clk); while (!cq_tready);
          end
          cq_tvalid <= 1'b0;
          cq_tuser <= '0;
          st_clear();
          cq_own = 1'b0;
          if (BP != 0) repeat (rndr(0, 3)) @(posedge clk);
        end else begin
          int n_;
          n_ = nq;
          nq = 0;
          for (int k = 0; k < n_; k++) begin
            for (int i = 0; i < q_pn[k]; i++) pay[i] = q_dw[k*MAXDW + 4 + i];
            enq_disc = q_disc[k];
            cq_send_ns(q_desc[k], q_fb[k], q_lb[k], q_pn[k], int'(q_desc[k][63:2]));
          end
          st_lock = 1'b0; cq_own = 1'b0;
        end
      end
    end
  endtask

  task automatic cq_send(input logic [127:0] desc, input logic [3:0] fbe, input logic [3:0] lbe,
                         input int ndw, input int addr_dw);
    begin
      if (CQ_ST != 0) begin
        st_enq(desc, 4, ndw, fbe, lbe);
        cq_flush();
      end else begin
        cq_send_ns(desc, fbe, lbe, ndw, addr_dw);
      end
    end
  endtask

  // one packet with tlast framing (no straddle)
  task automatic cq_send_ns(input logic [127:0] desc, input logic [3:0] fbe, input logic [3:0] lbe,
                            input int ndw, input int addr_dw);
    int ps, total, nb;
    bit disc_l;
    logic [CQ_TU-1:0] tu;
    begin
      disc_l = enq_disc; enq_disc = 1'b0;
      for (int i = 0; i < MAXDW; i++) cqs[i] = 32'h0;
      for (int i = 0; i < 4; i++) cqs[i] = desc[i*32 +: 32];
      if (ndw == 0) begin
        ps = 4; total = 4;
      end else begin
        ps = ADDR_MODE ? ps_addr(4, addr_dw) : 4;
        total = ps + ndw;
        for (int i = 0; i < ndw; i++) cqs[ps + i] = pay[i];
      end
      nb = (total + DPB - 1) / DPB;
      for (int b = 0; b < nb; b++) begin
        cq_tdata <= '0;
        cq_tkeep <= '0;
        for (int i = 0; i < DPB; i++) begin
          if (b*DPB + i < total) begin
            cq_tdata[i*32 +: 32] <= cqs[b*DPB + i];
            cq_tkeep[i] <= 1'b1;
          end
        end
        tu = '0;
        tu[3:0] = fbe;
        if (W512) tu[11:8] = lbe; else tu[7:4] = lbe;
        if (b == 0) begin
          if (W512) tu[80] = 1'b1; else tu[40] = 1'b1;
        end
        if (b == nb - 1 && W512) tu[86] = 1'b1;
        if (b == nb - 1 && disc_l) begin if (W512) tu[96] = 1'b1; else tu[41] = 1'b1; end
        cq_tuser <= tu;
        cq_tlast <= (b == nb - 1);
        cq_tvalid <= 1'b1;
        do @(posedge clk); while (!cq_tready);
      end
      cq_tvalid <= 1'b0;
      cq_tlast <= 1'b0;
      if (BP != 0) repeat (rndr(0, 3)) @(posedge clk);
    end
  endtask

  function automatic logic [127:0] mk_desc(input logic [63:0] byte_addr, input int ndw, input int typ,
                                           input int tag, input int rid, input int bar);
    logic [127:0] d;
    begin
      d = '0;
      d[1:0]    = 2'b00;
      d[63:2]   = byte_addr[63:2];
      d[74:64]  = 11'(ndw);
      d[78:75]  = 4'(typ);
      d[95:80]  = 16'(rid);
      d[103:96] = 8'(tag);
      d[111:104]= 8'h00;
      d[114:112]= 3'(bar);
      d[120:115]= 6'd16;
      d[123:121]= 3'd2;                 // TC (copied back)
      d[126:124]= 3'd1;                 // attr (copied back)
      mk_desc = d;
    end
  endfunction

  // reference model of BAR0 RAM
  logic [7:0] refram [0:65535];
  initial for (int i = 0; i < 65536; i++) refram[i] = 8'h00;

  task automatic pio_write(input int addr, input int ndw, input logic [3:0] fbe, input logic [3:0] lbe,
                           input bit is_reg);
    logic [3:0] be;
    begin
      cq_send(mk_desc(64'(addr), ndw, 1, 0, 16'h0100, 0), fbe, lbe, ndw, addr/4);
      for (int k = 0; k < ndw; k++) begin
        be = ((k == 0) ? fbe : 4'hF) & ((k == ndw - 1 && ndw > 1) ? lbe : 4'hF);
        if (!is_reg)
          for (int b = 0; b < 4; b++)
            if (be[b]) refram[addr + k*4 + b] = pay[k][b*8 +: 8];
      end
    end
  endtask

  function automatic int ctz4(input logic [3:0] be);
    begin ctz4 = be[0] ? 0 : be[1] ? 1 : be[2] ? 2 : 3; end
  endfunction
  function automatic int clz4(input logic [3:0] be);
    begin clz4 = be[3] ? 0 : be[2] ? 1 : be[1] ? 2 : be[0] ? 3 : 0; end
  endfunction

  task automatic wait_cc(input int n, input int tmo);
    int t;
    begin
      t = 0;
      while (cc_npk < n && t < tmo) begin @(posedge clk); t++; end
      if (cc_npk < n) fail("TB: timed out waiting for completions");
      repeat (20) @(posedge clk);
      if (cc_npk > n) fail("DUT: more completions than expected");
    end
  endtask

  // completions the DUT must produce for a read of nbytes at addr (split at the read completion boundary, 64 B, and max payload)
  function automatic int ncomp(input int a0, input int nbytes);
    int c2, n2, l2, mps;
    begin
      mps = 128 << cfg_mps;
      c2 = a0; n2 = 0;
      while (c2 < a0 + nbytes) begin
        l2 = c2 + mps; l2 = l2 - (l2 % 64);
        c2 = (l2 < a0 + nbytes) ? l2 : a0 + nbytes;
        n2++;
      end
      ncomp = n2;
    end
  endfunction

  // read request descriptor fields for nbytes at RAM-space address addr (any alignment)
  task automatic rd_fields(input int addr, input int nbytes, output int adw, output int ndw,
                           output logic [3:0] fbe, output logic [3:0] lbe);
    int a0, a1;
    begin
      a0 = addr; a1 = addr + nbytes;
      adw = a0 / 4;
      ndw = (a1 + 3) / 4 - adw;
      fbe = 4'hF << (a0 % 4);
      lbe = (a1 % 4 == 0) ? 4'hF : 4'((1 << (a1 % 4)) - 1);
      if (ndw == 1) begin fbe = fbe & lbe; lbe = 4'h0; end
    end
  endtask

  // check the CplD packets of one read, starting at captured packet pk0; pk1 = first packet after them
  task automatic pio_read_verify(input int addr, input int nbytes, input int tag, input int pk0, output int pk1);
    int a0, a1, cur, nxt, lim, pk, ps, dwc, bc, gaps_ok, mps, nbad;
    logic [31:0] w0, w1, w2, dwv;
    logic [7:0] got;
    begin
      a0 = addr; a1 = addr + nbytes;
      mps = 128 << cfg_mps;
      cur = a0; pk = pk0;
      while (cur < a1 && pk < cc_npk) begin
        lim = cur + mps; lim = lim - (lim % 64);
        nxt = (lim < a1) ? lim : a1;
        dwc = (nxt + 3) / 4 - cur / 4;
        bc  = a1 - cur;
        w0 = ccp[pk*MAXDW + 0]; w1 = ccp[pk*MAXDW + 1]; w2 = ccp[pk*MAXDW + 2];
        ps = ADDR_MODE ? ps_addr(3, cur / 4) : 3;
        chk(w0[6:0] == 7'(cur), "CplD: lower address");
        chk(w0[28:16] == 13'(bc), "CplD: byte count");
        chk(w0[9:8] == 2'b00 && w0[29] == 1'b0, "CplD: AT/locked");
        chk(w1[10:0] == 11'(dwc), "CplD: dword count");
        chk(w1[13:11] == 3'b000, "CplD: status SC");
        chk(w1[31:16] == 16'h0100, "CplD: requester id");
        chk(w2[7:0] == 8'(tag), "CplD: tag");
        chk(w2[27:25] == 3'd2 && w2[30:28] == 3'd1, "CplD: TC/attr copied");
        chk(w2[24] == 1'b0, "CplD: completer id enable must be 0 on an endpoint");
        chk(ccp_n[pk] == ps + dwc, $sformatf("CplD: packet dword count %0d, expected %0d (start dword %0d, %0d payload dwords, address %0d)", ccp_n[pk], ps + dwc, ps, dwc, cur));
        // null gap in address-aligned mode
        gaps_ok = 1;
        for (int g = 3; g < ps; g++) if (ccp[pk*MAXDW + g] !== 32'h0) gaps_ok = 0;
        chk(gaps_ok == 1, "CplD: gap dwords must be null");
        nbad = 0;
        for (int x = cur; x < nxt; x++) begin
          dwv = ccp[pk*MAXDW + ps + (x/4 - cur/4)];
          got = dwv[(x%4)*8 +: 8];
          checks++;
          if (got !== refram[x]) begin
            nbad++;
            if (nbad == 1) fail($sformatf("CplD: data byte at %0d: got %02x exp %02x", x, got, refram[x]));
          end
        end
        cur = nxt; pk++;
      end
      chk(cur == a1, "CplD: sequence covers the request exactly");
      pk1 = pk;
    end
  endtask

  // read nbytes from RAM-space address `addr` (any alignment); check the whole CplD sequence
  task automatic pio_read_check(input int addr, input int nbytes, input int tag, input bit use_ref,
                                input logic [31:0] expect_reg0);
    int adw, ndw, pk;
    logic [3:0] fbe, lbe;
    begin
      rd_fields(addr, nbytes, adw, ndw, fbe, lbe);
      cc_npk = 0; cc_cur = 0;
      cq_send(mk_desc(64'(adw*4), ndw, 0, tag, 16'h0100, 0), fbe, lbe, 0, adw);
      wait_cc(ncomp(addr, nbytes), 200000);
      pio_read_verify(addr, nbytes, tag, 0, pk);
      chk(pk == cc_npk, "CplD: no extra packets");
    end
  endtask

  // ---- batches: several TLPs queued and sent as one stream (one beat can carry two of them with CQ straddle) ----
  int vr_a [0:15];
  int vr_n [0:15];
  int vr_t [0:15];
  int nvr = 0;
  task automatic enq_read(input int addr, input int nbytes, input int tag);
    int adw, ndw;
    logic [3:0] fbe, lbe;
    begin
      rd_fields(addr, nbytes, adw, ndw, fbe, lbe);
      st_enq(mk_desc(64'(adw*4), ndw, 0, tag, 16'h0100, 0), 4, 0, fbe, lbe);
      q_pn[nq-1] = 0;
      vr_a[nvr] = addr; vr_n[nvr] = nbytes; vr_t[nvr] = tag; nvr++;
    end
  endtask
  // memory write of pay[0..ndw-1] at byte address addr (dword aligned) to BAR `bar`; the reference RAM follows for BAR 0
  task automatic enq_write(input int addr, input int ndw, input logic [3:0] fbe, input logic [3:0] lbe, input int bar);
    logic [3:0] be;
    begin
      st_enq(mk_desc(64'(addr), ndw, 1, 0, 16'h0100, bar), 4, ndw, fbe, lbe);
      if (bar == 0)
        for (int k = 0; k < ndw; k++) begin
          be = ((k == 0) ? fbe : 4'hF) & ((k == ndw - 1 && ndw > 1) ? lbe : 4'hF);
          for (int b = 0; b < 4; b++)
            if (be[b]) refram[addr + k*4 + b] = pay[k][b*8 +: 8];
        end
    end
  endtask
  // send the queue, wait for every queued read's completions and check them in request order
  task automatic batch_run();
    int tot, pk;
    begin
      tot = 0;
      for (int i = 0; i < nvr; i++) tot += ncomp(vr_a[i], vr_n[i]);
      cc_npk = 0; cc_cur = 0;
      cq_flush();
      if (tot > 0) wait_cc(tot, 400000);
      else repeat (100) @(posedge clk);
      pk = 0;
      for (int i = 0; i < nvr; i++) pio_read_verify(vr_a[i], vr_n[i], vr_t[i], pk, pk);
      chk(pk == cc_npk, "batch: completion count");
      nvr = 0;
    end
  endtask

  task automatic reg_write(input int idx, input logic [31:0] v);
    begin
      pay[0] = v;
      pio_write(32'hF000 + idx*4, 1, 4'hF, 4'h0, 1'b1);
    end
  endtask

  task automatic reg_read_expect(input int idx, input logic [31:0] v, input logic [31:0] mask);
    logic [31:0] got;
    begin
      cc_npk = 0; cc_cur = 0;
      cq_send(mk_desc(64'(32'hF000 + idx*4), 1, 0, 8'h55, 16'h0100, 0), 4'hF, 4'h0, 0, (32'hF000 + idx*4)/4);
      wait_cc(1, 100000);
      got = ccp[0*MAXDW + (ADDR_MODE ? ps_addr(3, (32'hF000 + idx*4)/4) : 3)];
      chk((got & mask) == (v & mask), $sformatf("register %0d: got %08x exp %08x", idx, got, v));
    end
  endtask

  // ---------------- DMA test ----------------
  task automatic dma_run(input int src_off, input int len, input int dst, input bit expect_err, input bit pre_fail,
                         input int inj_tag);
    int t, msi0, att0, bad;
    logic [31:0] xr;
    begin
      msi0 = msi_ok; att0 = msi_attempts;
      for (int i = 0; i < 256; i++) tag_out[i] = 1'b0;
      rd_req_seen = 0; rq_wr_pkts = 0; rq_rd_pkts = 0; wr_seq_exp = 0;
      // random source data in the host window
      for (int i = 0; i < len; i++) begin
        xr = rnd();
        hmem[src_off + i] = xr[7:0];
      end
      for (int i = 0; i < len; i++) hmem[src_off + len + i] = 8'hEE;
      inject_ur_at = inj_tag;
      msi_fail_next = pre_fail;
      reg_write(0, HBASE[31:0] + 32'(src_off));
      reg_write(1, HBASE[63:32]);
      reg_write(2, 32'(len));
      reg_write(3, 32'(dst));
      resp_en = 1'b1;
      reg_write(4, 32'h1);
      t = 0;
      while (msi_ok == msi0 && t < 3_000_000) begin @(posedge clk); t++; end
      chk(msi_ok == msi0 + 1, "DMA: exactly one MSI delivered");
      repeat (30) @(posedge clk);
      chk(msi_ok == msi0 + 1, "DMA: no extra MSI");
      chk(msi_attempts == att0 + 1 + (pre_fail ? 1 : 0), "DMA: MSI attempts (one, plus one retry after fail)");
      resp_en = 1'b0;
      reg_read_expect(5, expect_err ? 32'h0000_0003 : 32'h0000_0001, 32'h0000_000F);
      if (!expect_err) begin
        chk(rd_req_seen > 0, "DMA: issued reads");
        bad = 0;
        for (int i = 0; i < len; i++) if (hmem[src_off + len + i] !== hmem[src_off + i]) bad++;
        chk(bad == 0, $sformatf("DMA: write-back differs in %0d bytes", bad));
        // the RAM must hold the data at DST_OFFSET (read back through the PIO path)
        for (int i = 0; i < len; i++) refram[dst + i] = hmem[src_off + i];
        if (dst + len <= 32'hF000) begin
          pio_read_check(dst, (len < 300) ? len : 300, 8'h21, 1'b1, 32'h0);
          pio_read_check(dst + len - ((len < 300) ? len : 300), (len < 300) ? len : 300, 8'h22, 1'b1, 32'h0);
        end
      end else begin
        chk(rq_wr_pkts == 0, "DMA error: no write-back must be issued");
      end
      // clear status
      reg_write(5, 32'h0000_000B);
      reg_read_expect(5, 32'h0, 32'hFFFF_FFFF);
    end
  endtask

  // a discontinued write (never lands) and the same queued into a batch
  task automatic pio_write_disc(input int addr, input int ndw, input logic [3:0] fbe, input logic [3:0] lbe);
    begin
      enq_disc = 1'b1;
      cq_send(mk_desc(64'(addr), ndw, 1, 0, 16'h0100, 0), fbe, lbe, ndw, addr/4);
    end
  endtask
  task automatic enq_write_disc(input int addr, input int ndw, input logic [3:0] fbe, input logic [3:0] lbe);
    begin
      enq_disc = 1'b1;
      st_enq(mk_desc(64'(addr), ndw, 1, 0, 16'h0100, 0), 4, ndw, fbe, lbe);
    end
  endtask

  // read one dword of BAR0 (any address, including the MSI-X PBA window)
  task automatic read_dw(input int addr, output logic [31:0] v);
    begin
      cc_npk = 0; cc_cur = 0;
      cq_send(mk_desc(64'(addr), 1, 0, 8'h5A, 16'h0100, 0), 4'hF, 4'h0, 0, addr/4);
      wait_cc(1, 100000);
      v = ccp[0*MAXDW + (ADDR_MODE ? ps_addr(3, addr/4) : 3)];
    end
  endtask

  // MSI-X table entry `vec` (written through BAR0 like a host driver): message address, data, vector control (bit 0 = masked)
  task automatic msix_set(input int vec, input logic [63:0] a, input logic [31:0] d, input bit masked);
    begin
      pay[0] = a[31:0]; pay[1] = a[63:32]; pay[2] = d; pay[3] = {31'h0, masked};
      pio_write(TBL_OFF + vec*16, 4, 4'hF, 4'hF, 1'b0);
    end
  endtask
  task automatic msix_ctrl(input int vec, input bit masked);
    begin
      pay[0] = {31'h0, masked};
      pio_write(TBL_OFF + vec*16 + 12, 1, 4'hF, 4'h0, 1'b0);
    end
  endtask

  // a 16-byte DMA whose completion raises MSI-X vector `vec` (IRQ_CTRL bit 0, vector in bits 15:8); returns the STATUS read
  // after DONE / ERROR / MSI_FAIL showed up
  task automatic irq_dma(input int vec, input bit msix_sel, output logic [31:0] status);
    int n;
    logic [31:0] v;
    begin
      for (int i = 0; i < 256; i++) tag_out[i] = 1'b0;
      rd_req_seen = 0; wr_seq_exp = 0; inject_ur_at = -1;
      for (int i = 0; i < 16; i++) hmem[32'hA000 + i] = 8'(i + vec);
      reg_write(5, 32'h0000_000B);
      reg_write(0, HBASE[31:0] + 32'hA000);
      reg_write(1, HBASE[63:32]);
      reg_write(2, 32'd16);
      reg_write(3, 32'h0020);
      reg_write(6, {16'h0, 8'(vec), 6'h0, 1'b0, msix_sel});
      resp_en = 1'b1;
      reg_write(4, 32'h1);
      n = 0;
      v = 32'h0;
      while (!(v[0] || v[1]) && n < 400) begin read_dw(32'hF014, v); n++; end
      resp_en = 1'b0;
      repeat (150) @(posedge clk);          // the scan of ep_msix and the message round trip
      read_dw(32'hF014, status);
    end
  endtask

  // ---------------- main sequence ----------------
  initial begin
    for (int i = 0; i < 65536; i++) hmem[i] = 8'h00;
    repeat (10) @(posedge clk);
    rst <= 1'b0;
    repeat (10) @(posedge clk);

    // --- PIO: aligned write + read back (1 KiB), both MPS settings
    for (int i = 0; i < 256; i++) pay[i] = rnd();
    pio_write(32'h0100, 64, 4'hF, 4'hF, 1'b0);
    cfg_mps = 2'd0;
    pio_read_check(32'h0100, 256, 8'h11, 1'b1, 32'h0);
    cfg_mps = 2'd1;
    pio_read_check(32'h0100, 256, 8'h12, 1'b1, 32'h0);
    cfg_mps = 2'd3;
    pio_read_check(32'h0100, 256, 8'h13, 1'b1, 32'h0);

    // --- PIO: partial byte enables
    pay[0] = 32'hA1B2C3D4;
    pio_write(32'h0300, 1, 4'b0101, 4'h0, 1'b0);
    pay[0] = 32'h11223344; pay[1] = 32'h55667788;
    pio_write(32'h0310, 2, 4'b1100, 4'b0011, 1'b0);
    pay[0] = 32'hCAFEF00D; pay[1] = 32'h01020304; pay[2] = 32'h99887766;
    pio_write(32'h0320, 3, 4'b1000, 4'b0001, 1'b0);
    pay[0] = 32'hDEADBEEF;
    pio_write(32'h0330, 1, 4'b0000, 4'h0, 1'b0);        // zero-length write: no effect
    cfg_mps = 2'd0;
    pio_read_check(32'h02F0, 96, 8'h14, 1'b1, 32'h0);

    // --- PIO: reads of every small length and alignment
    for (int a = 0; a < 8; a++) begin
      for (int l = 1; l <= 9; l++) begin
        pio_read_check(32'h0100 + 32'(a) + 32'(l)*3, l, 8'(32 + a), 1'b1, 32'h0);
      end
    end
    // --- PIO: reads that cross RCB boundaries / split at MPS, unaligned
    cfg_mps = 2'd0;
    pio_read_check(32'h0137, 300, 8'h15, 1'b1, 32'h0);
    cfg_mps = 2'd1;
    pio_read_check(32'h0111, 700, 8'h16, 1'b1, 32'h0);
    cfg_mps = 2'd2;
    pio_read_check(32'h0103, 1000, 8'h17, 1'b1, 32'h0);
    cfg_mps = 2'd0;

    // --- unsupported requests
    cc_npk = 0; cc_cur = 0;
    cq_send(mk_desc(64'h0000_0040, 1, 2, 8'h66, 16'h0100, 0), 4'hF, 4'h0, 0, 16);      // IO read
    wait_cc(1, 100000);
    begin
      int psu;
      logic [127:0] ed;
      psu = ADDR_MODE ? ps_addr(3, 0) : 3;
      chk(ccp_n[0] == psu + 5, "UR: error completion is 8 dwords (3 desc + 5)");
      chk(ccp[1][13:11] == 3'b001, "UR: status field");
      chk(ccp[1][10:0] == 11'd0, "UR: dword count 0");
      chk(ccp[2][7:0] == 8'h66 && ccp[1][31:16] == 16'h0100, "UR: tag / requester id");
      chk(ccp[0][28:16] == 13'd4, "UR: byte count");
      chk(ccp[psu + 0][3:0] == 4'hF, "UR: dword 4 first_be copy");
      ed = mk_desc(64'h40, 1, 2, 8'h66, 16'h0100, 0);
      for (int q = 0; q < 4; q++) chk(ccp[psu + 1 + q] == ed[q*32 +: 32], "UR: request descriptor dword echoed");
    end
    cc_npk = 0; cc_cur = 0;
    cq_send(mk_desc(64'h0000_0040, 1, 3, 8'h67, 16'h0100, 0), 4'hF, 4'h0, 1, 16);      // IO write (has payload)
    wait_cc(1, 100000);
    chk(ccp[1][13:11] == 3'b001, "UR for IO write");
    cc_npk = 0; cc_cur = 0;
    cq_send(mk_desc(64'h0000_0040, 1, 0, 8'h68, 16'h0100, 1), 4'hF, 4'h0, 0, 16);      // MRd to BAR1
    wait_cc(1, 100000);
    chk(ccp[1][13:11] == 3'b001, "UR for memory read to an unsupported BAR");
    cc_npk = 0; cc_cur = 0;
    pay[0] = 32'h5A5A5A5A;
    cq_send(mk_desc(64'h0000_0040, 1, 1, 8'h69, 16'h0100, 2), 4'hF, 4'h0, 1, 16);      // MWr to BAR2: dropped
    cq_send(mk_desc(64'h0000_0000, 0, 4'hC, 8'h6A, 16'h0100, 0), 4'hF, 4'hF, 0, 0);    // message: dropped
    repeat (200) @(posedge clk);
    chk(cc_npk == 0, "posted requests must not produce completions");
    pio_read_check(32'h0040, 4, 8'h6B, 1'b1, 32'h0);                                  // dropped write did not land

    // --- zero-length memory read: one completion, byte count 1, one dummy dword
    cc_npk = 0; cc_cur = 0;
    cq_send(mk_desc(64'h0000_0104, 1, 0, 8'h6C, 16'h0100, 0), 4'h0, 4'h0, 0, 65);
    wait_cc(1, 100000);
    chk(ccp[0][6:0] == 7'h04, "zero-length read completion: lower address");
    chk(ccp[0][28:16] == 13'd1 && ccp[1][10:0] == 11'd1 && ccp[1][13:11] == 3'b000, "zero-length read completion");
    chk(ccp[ADDR_MODE ? ps_addr(3, 65) : 3] == 32'h0, "zero-length read payload is null");

    // --- register window
    reg_write(2, 32'h0000_0123);
    reg_read_expect(2, 32'h0000_0123, 32'hFFFF_FFFF);
    reg_write(2, 32'h0);

    // --- batches of TLPs sent as one stream (with CQ straddle: two TLPs per beat, a TLP ending in the lower half and the next
    //     starting in the upper half, back-to-back completions for different tags; otherwise the same TLPs one packet at a time)
    cfg_mps = 2'd0;
    for (int i = 0; i < 256; i++) pay[i] = rnd();
    pio_write(32'h0100, 64, 4'hF, 4'hF, 1'b0);
    // (a) two 4-dword reads: beat 0 holds dwords 0..3 and 8..11
    enq_read(32'h0100, 16, 8'h71);
    enq_read(32'h0110, 16, 8'h72);
    batch_run();
    // (b) two single-dword writes with different byte enables (second one in the upper half), then a read of both
    pay[0] = 32'hA5A5A5A5; enq_write(32'h1200, 1, 4'b0101, 4'h0, 0);
    pay[0] = 32'h5A5A5A5A; enq_write(32'h1204, 1, 4'b1010, 4'h0, 0);
    enq_read(32'h1200, 8, 8'h73);
    batch_run();
    // (c) a 14-dword write (18-dword TLP: ends at dword 1 of the next beat), a read in the upper half, another read next beat
    for (int i = 0; i < 14; i++) pay[i] = rnd();
    enq_write(32'h1300, 14, 4'hF, 4'hF, 0);
    enq_read(32'h1300, 56, 8'h74);
    enq_read(32'h1310, 40, 8'h75);
    batch_run();
    // (d) a write that fills exactly one beat (12 payload dwords), a dropped write to BAR2, a read, a zero-length write, a read
    for (int i = 0; i < 12; i++) pay[i] = rnd();
    enq_write(32'h1400, 12, 4'hF, 4'hF, 0);
    pay[0] = 32'h13572468; enq_write(32'h1440, 1, 4'hF, 4'h0, 2);
    enq_read(32'h1400, 48, 8'h76);
    pay[0] = 32'hDEADBEEF; enq_write(32'h1480, 1, 4'h0, 4'h0, 0);
    enq_read(32'h1470, 32, 8'h77);
    batch_run();
    // (e) three small reads and a write in a row
    pay[0] = 32'h0BADF00D; pay[1] = 32'hFEEDC0DE;
    enq_read(32'h0104, 4, 8'h78);
    enq_write(32'h1500, 2, 4'hF, 4'hF, 0);
    enq_read(32'h1500, 8, 8'h79);
    enq_read(32'h0108, 4, 8'h7A);
    batch_run();
    // (f) random batches of reads (region 0x100..0x1FF, unchanged here) and writes (region 0x1000..0x10FF)
    for (int it = 0; it < 24; it++) begin
      int nt, kk, la, ll, wn;
      logic [3:0] f_, l_;
      nt = rndr(1, 5);
      for (int t = 0; t < nt; t++) begin
        kk = rndr(0, 2);
        if (kk == 0) begin
          la = 32'h0100 + rndr(0, 100);
          ll = rndr(1, 60);
          enq_read(la, ll, 8'h80 + 8'(it*5 + t));
        end else begin
          wn = rndr(1, 20);
          for (int i = 0; i < wn; i++) pay[i] = rnd();
          f_ = 4'(rndr(0, 15)); l_ = 4'(rndr(0, 15));
          if (rndr(0, 3) != 0) begin f_ = 4'hF; l_ = 4'hF; end
          enq_write(32'h1000 + 4*rndr(0, 40), wn, f_, l_, 0);
        end
      end
      batch_run();
    end
    pio_read_check(32'h1000, 256, 8'h7E, 1'b1, 32'h0);
    pio_read_check(32'h1200, 256, 8'h7F, 1'b1, 32'h0);
    pio_read_check(32'h1400, 256, 8'h7D, 1'b1, 32'h0);

    // --- discontinue: a discontinued write is rolled back (it neither lands in the RAM nor reaches the register window); in a
    //     stream the TLP behind it starts in a later beat (S14)
    cfg_mps = 2'd0;
    for (int i = 0; i < 40; i++) pay[i] = rnd();
    pio_write(32'h1600, 20, 4'hF, 4'hF, 1'b0);                       // the good data
    for (int i = 0; i < 40; i++) pay[i] = ~pay[i];
    pio_write_disc(32'h1600, 20, 4'hF, 4'hF);                         // same address, other data, discontinued: must not land
    pay[0] = 32'hFACEFEED;
    pio_write_disc(32'h1650, 1, 4'hF, 4'h0);
    pio_read_check(32'h1600, 96, 8'h7C, 1'b1, 32'h0);
    for (int i = 0; i < 4; i++) pay[i] = rnd();
    enq_write(32'h1700, 4, 4'hF, 4'hF, 0);
    for (int i = 0; i < 4; i++) pay[i] = rnd();
    enq_write_disc(32'h1710, 4, 4'hF, 4'hF);
    for (int i = 0; i < 4; i++) pay[i] = rnd();
    enq_write(32'h1720, 4, 4'hF, 4'hF, 0);
    for (int i = 0; i < 4; i++) pay[i] = rnd();
    enq_write_disc(32'h1730, 2, 4'hF, 4'hF);
    enq_read(32'h1700, 64, 8'h7B);
    batch_run();
    // a discontinued GO must not start the DMA engine (LEN = 0 would make a started run fail with ERROR and raise an MSI)
    begin
      int msi_b;
      msi_b = msi_ok;
      reg_write(2, 32'h0);
      pay[0] = 32'h1;
      pio_write_disc(32'hF010, 1, 4'hF, 4'h0);
      repeat (200) @(posedge clk);
      reg_read_expect(5, 32'h0, 32'hFFFF_FFFF);
      chk(msi_ok == msi_b && msi_attempts == msi_ok, "rollback: a discontinued GO started the DMA engine");
    end

    // --- DMA runs
    cfg_mps = 2'd1; cfg_mrrs = 3'd0;
    dma_run(32'h0F00, 8192, 32'h0400, 1'b0, 1'b0, -1);
    cfg_mps = 2'd0; cfg_mrrs = 3'd2;
    dma_run(32'h5004, 3000, 32'h2008, 1'b0, 1'b0, -1);
    cfg_mps = 2'd3; cfg_mrrs = 3'd5;
    dma_run(32'h8010, 4096, 32'h4000, 1'b0, 1'b1, -1);          // MSI fail once, retry
    cfg_mps = 2'd0; cfg_mrrs = 3'd0;
    dma_run(32'hA000, 16, 32'h0020, 1'b0, 1'b0, -1);            // tiny
    cfg_mps = 2'd0; cfg_mrrs = 3'd0;
    dma_run(32'hB000, 4096, 32'h6000, 1'b1, 1'b0, 3);           // UR for tag 3
    dma_run(32'hC000, 0, 32'h0100, 1'b1, 1'b0, -1);             // LEN = 0 is rejected
    cfg_mps = 2'd1; cfg_mrrs = 3'd1;
    dma_run(32'hD000, 2048, 32'h0800, 1'b0, 1'b0, -1);          // good again after an error

    // --- MSI-X: table in BAR0, PBA at PBA_OFF, per-vector and function mask, enable
    begin
      logic [31:0] st_, pb_;
      int m0, ok0;
      msix_en_r = 1'b1;
      msix_set(3, 64'h0000_00FE_E000_3000, 32'hA3A3_0003, 1'b0);
      msix_set(5, 64'h0000_00FE_E000_5000, 32'hA5A5_0005, 1'b1);       // masked
      msix_set(7, 64'h0000_00FE_E000_7000, 32'hA7A7_0007, 1'b0);
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0, "PBA is not clear after reset");
      // (1) unmasked vector: one message with the table entry's address / data, PBA bit clear
      m0 = msix_msgs; ok0 = msi_ok;
      irq_dma(3, 1'b1, st_);
      chk(msix_msgs == m0 + 1 && msix_last_addr == 64'h0000_00FE_E000_3000 && msix_last_data == 32'hA3A3_0003, "MSI-X: message of vector 3");
      chk(st_[3:0] == 4'h1, $sformatf("MSI-X unmasked: STATUS %08x (want DONE only)", st_));
      chk(msi_ok == ok0, "MSI-X: an MSI was raised");
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0, "PBA bit set after the message was sent");
      // (2) masked vector: no message, the PBA bit is set, DMA still completes without MSI_FAIL
      m0 = msix_msgs;
      irq_dma(5, 1'b1, st_);
      chk(msix_msgs == m0, "MSI-X: a message was sent for a masked vector");
      chk(st_[3:0] == 4'h1, $sformatf("MSI-X masked vector: STATUS %08x (want DONE, no MSI_FAIL, not BUSY)", st_));
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0000_0020, $sformatf("PBA after a masked vector 5: %08x", pb_));
      // PBA is read only
      pay[0] = 32'hFFFF_FFFF;
      pio_write(PBA_OFF, 1, 4'hF, 4'h0, 1'b0);
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0000_0020, $sformatf("PBA changed by a write: %08x", pb_));
      // unmask: the pending message is delivered, then the bit clears
      msix_ctrl(5, 1'b0);
      repeat (150) @(posedge clk);
      chk(msix_msgs == m0 + 1 && msix_last_addr == 64'h0000_00FE_E000_5000 && msix_last_data == 32'hA5A5_0005, "MSI-X: delivery on unmask");
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0, $sformatf("PBA after the unmask delivery: %08x", pb_));
      // (3) function mask: pending while masked, delivered when the mask drops
      msix_mask_r = 1'b1;
      m0 = msix_msgs;
      irq_dma(7, 1'b1, st_);
      chk(msix_msgs == m0 && st_[3:0] == 4'h1, "MSI-X function mask: message sent or MSI_FAIL set");
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0000_0080, $sformatf("PBA with the function masked: %08x", pb_));
      msix_mask_r = 1'b0;
      repeat (150) @(posedge clk);
      chk(msix_msgs == m0 + 1 && msix_last_data == 32'hA7A7_0007, "MSI-X: delivery when the function mask drops");
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0, "PBA after the function unmask");
      // (4) MSI-X disabled: MSI_FAIL, no message, no pending bit
      msix_en_r = 1'b0;
      m0 = msix_msgs;
      irq_dma(3, 1'b1, st_);
      chk(msix_msgs == m0 && st_[3] == 1'b1, $sformatf("MSI-X disabled: STATUS %08x (want MSI_FAIL)", st_));
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0, "PBA bit set while MSI-X is disabled");
      msix_en_r = 1'b1;
      // (5) a vector outside the table
      irq_dma(40, 1'b1, st_);
      chk(st_[3] == 1'b1, $sformatf("MSI-X vector outside the table: STATUS %08x (want MSI_FAIL)", st_));
      // (6) the message fails once: retried until it is sent
      msix_fail_cnt = 1;
      m0 = msix_msgs;
      irq_dma(3, 1'b1, st_);
      chk(msix_msgs == m0 + 2 && st_[3:0] == 4'h1, $sformatf("MSI-X retry: %0d messages, STATUS %08x", msix_msgs - m0, st_));
      read_dw(PBA_OFF, pb_);
      chk(pb_ == 32'h0, "PBA after the retried message");
      // back to the MSI of the other tests
      reg_write(5, 32'h0000_000B);
      reg_write(6, 32'h0);
    end

    repeat (50) @(posedge clk);
    if (CC_ST != 0 && W512) begin
      chk(cc_two_start > 0, "coverage: no CC beat with two TLP starts");
      chk(cc_two_end > 0, "coverage: no CC beat with two TLP ends");
    end
    if (RQ_ST != 0 && W512) begin
      chk(rq_two_start > 0, "coverage: no RQ beat with two TLP starts");
      chk(rq_two_end > 0, "coverage: no RQ beat with two TLP ends");
    end
    $display("TB INFO: output straddle coverage CC(two starts, two ends)=%0d,%0d RQ=%0d,%0d; msix messages %0d",
             cc_two_start, cc_two_end, rq_two_start, rq_two_end, msix_msgs);
    if (CQ_ST != 0) begin
      chk(cv_ns2[0] > 0, "coverage: no CQ beat with two TLPs");
      chk(cv_lh[0] > 0, "coverage: no CQ TLP started in the upper half after one ended in the lower half");
      chk(cv_cont[0] > 0, "coverage: no CQ TLP ended in the lower half after starting in an earlier beat with the next one starting in the upper half");
    end
    if (RC_ST != 0) begin
      chk(cv_ns2[W512 ? 1 : 2] > 0, "coverage: no RC beat with two TLPs");
      chk(cv_lh[W512 ? 1 : 2] > 0, "coverage: no RC TLP started in a beat in which another ended");
      if (W512 && RC_4 != 0) begin
        chk(cv_ns3[1] > 0, "coverage: no RC beat with three TLPs");
        chk(cv_ns4[1] > 0, "coverage: no RC beat with four TLPs");
      end
      if (W512 && RC_4 == 0) chk(cv_ns3[1] == 0 && cv_ns4[1] == 0, "RC 2-TLP mode: more than two TLPs in a beat");
    end
    $display("TB INFO: straddle coverage CQ(2,3,4 TLPs/beat; lh; cont)=%0d,%0d,%0d;%0d;%0d RC512=%0d,%0d,%0d;%0d;%0d RC256=%0d,%0d,%0d;%0d;%0d",
             cv_ns2[0], cv_ns3[0], cv_ns4[0], cv_lh[0], cv_cont[0], cv_ns2[1], cv_ns3[1], cv_ns4[1], cv_lh[1], cv_cont[1],
             cv_ns2[2], cv_ns3[2], cv_ns4[2], cv_lh[2], cv_cont[2]);
    $display("TB INFO: AXI_W=%0d ADDR_MODE=%0d BP=%0d checks=%0d errors=%0d rq_wr_pkts=%0d max_wr_bytes=%0d max_rd_bytes=%0d msi_ok=%0d",
             AXI_W, ADDR_MODE, BP, checks, errors, rq_wr_pkts, rq_max_wr_bytes, rq_max_rd_bytes, msi_ok);
    if (errors == 0) $display("TB RESULT: PASS (AXI_W=%0d ADDR_MODE=%0d BP=%0d checks=%0d)", AXI_W, ADDR_MODE, BP, checks);
    else             $display("TB RESULT: FAIL (AXI_W=%0d ADDR_MODE=%0d errors=%0d)", AXI_W, ADDR_MODE, errors);
    $finish;
  end
endmodule
