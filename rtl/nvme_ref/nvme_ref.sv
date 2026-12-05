// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SV reference NVMe controller, written from NVM Express Base 2.4, NVM Command Set 1.3 and NVMe over PCIe Transport 1.4 independently of
// the Rust model (crates/nvme), behind the simple register bus and 16-byte DMA bus of rtl/nvme_ref/axi_adapt.sv (same ports and
// parameters as the foreign module `nvme_user`).
//
// Implemented:
// * Controller properties (Base 3.1.4): CAP, VS, INTMS / INTMC, CC with the enable / reset / shutdown handshakes of CSTS.RDY and
//   CSTS.SHST, AQA, ASQ, ACQ, CRTO; doorbells at 1000h + n * (4 << DSTRD) (Transport 3.1.2) with the Invalid Doorbell Write Value
//   asynchronous event (Base 3.3.1.2); the test hooks of the BAR at F00h (defined here: F00h value 1 = a Namespace Attribute Changed
//   notice, F04h value 1 = a power cycle).
// * The Admin queue and I/O queue pairs 1 .. MAX_IOQ (any Submission Queue may name any Completion Queue), round robin arbitration
//   with completion queue flow control (Base 3.3.1.2.1).
// * Admin commands: Identify (CNS 00h 01h 02h 03h 05h 06h 07h 08h 10h 11h 12h 13h), Create / Delete I/O Submission / Completion
//   Queue, Get / Set Features (01h 02h 04h 05h 06h 07h 08h 09h 0Ah 0Bh; select 0, 1, 3), Get Log Page (00h 01h 02h 03h 04h 05h 12h
//   with offset and NUMD), Abort, Asynchronous Event Request (AERL 3), Format NVM (512 B and 4 KiB LBA formats).
// * NVM commands: Read, Write, Flush, Compare, Write Zeroes, Dataset Management (deallocate) on one namespace of 1 MiB.
// * Data pointers (Base 4.3): PRP entries and (chained) PRP lists for any memory page size CC.MPS selects, and SGLs (Data Block, Bit
//   Bucket, Segment, Last Segment; dword granular data blocks). Every data pointer is walked twice: a validating pass that moves no data
//   (an invalid pointer completes the command without touching host memory or the namespace) and the transfer pass. The transfer uses a
//   byte-lane shifter between the data stream and the 16-byte DMA beats with byte enables.
// * Interrupts: MSI vector 0 from the interrupt status of the completion queues with INTMS / INTMC masking (Transport 3.5.1, 3.5.2),
//   and with MSIX = 1 the MSI-X Table / PBA in BAR 0 (defined here: PBA 3000h, Table 4000h) with per-vector masking, interrupt
//   coalescing (Feature 08h; one aggregation time unit is 16 clocks, defined here) and the coalescing disable bit of Feature 09h.
//   An MSI-X message is a 4-byte posted write on the DMA bus.
// NOT implemented: non-contiguous queues (CAP.CQR = 0 with PC = 0 completes with Invalid Field), CMB, PMR.
module nvme_ref #(
  parameter integer DSTRD = 1, parameter integer MQES = 63, parameter integer MAX_IOQ = 4, parameter integer MDTS = 3,
  parameter integer CQR = 1, parameter integer MSIX = 0, parameter integer NVEC = 4, parameter integer CMB_KIB = 0,
  parameter integer PMR_KIB = 0, parameter integer CMB_FLAGS = 31
) (
  input  wire         clk, input wire rstn,
  input  wire         rb_req, input wire rb_we, input wire [23:0] rb_addr, input wire [31:0] rb_wdata, input wire [3:0] rb_be,
  output reg          rb_ack, output reg [31:0] rb_rdata,
  output reg          dm_req, output reg dm_we, output reg [31:0] dm_addr, output reg [127:0] dm_wdata, output reg [15:0] dm_be,
  input  wire         dm_ack, input wire [127:0] dm_rdata,
  output reg          irq, input wire irq_ack
);
  localparam integer NQ = MAX_IOQ + 1;                 // queue identifiers 0 (Admin) .. MAX_IOQ
  localparam integer NV = (MSIX != 0) ? NVEC : 1;      // interrupt vectors: MSI over the bridge has one
  localparam [31:0] MDTS_BYTES = (MDTS == 0) ? 32'd0 : (32'd4096 << MDTS);   // MDTS in units of CAP.MPSMIN (4 KiB)

  // status as {SCT[2:0], SC[7:0]} (Base Figures 102, 103; NVM Figure 17)
  localparam [10:0] ST_OK = 11'h000, ST_INV_OPC = 11'h001, ST_INV_FIELD = 11'h002, ST_ABORT_REQ = 11'h007, ST_INV_NS = 11'h00b,
                    ST_SEQ_ERR = 11'h00c, ST_SGL_SEG = 11'h00d, ST_SGL_LEN = 11'h00f, ST_SGL_TYPE = 11'h011, ST_PRP_OFF = 11'h013,
                    ST_LBA_RANGE = 11'h080,
                    ST_CQ_INVALID = 11'h100, ST_INV_QID = 11'h101, ST_INV_QSIZE = 11'h102, ST_AER_LIMIT = 11'h105, ST_INV_IV = 11'h108,
                    ST_INV_LOG = 11'h109, ST_INV_FMT = 11'h10a, ST_INV_QDEL = 11'h10c, ST_NOT_SAVEABLE = 11'h10d,
                    ST_CMP_FAIL = 11'h285;

  // ================================================================================================================================
  // state
  // ================================================================================================================================
  reg [63:0] now;
  // ---- properties
  reg [31:0] cc;
  reg        rdy;
  reg [1:0]  shst;
  reg [31:0] aqa, intms;
  reg [63:0] asq, acq;
  reg [7:0]  rdy_cnt;
  reg        rdy_to;
  reg [7:0]  shn_cnt;
  reg [31:0] hooks [0:3];
  wire       running = cc[0] && rdy && shst == 0;
  wire [3:0] mps = cc[10:7];
  wire [63:0] pg = 64'd4096 << mps;                    // memory page size (Base Figure 41, MPS)
  wire [63:0] pmask = pg - 64'd1;
  wire [5:0]  pshift = 6'd12 + {2'd0, mps};
  // CAP (Base Figure 36): MQES, CQR, TO = 1, DSTRD, CSS bit 37 (NVM command set), MPSMIN 0, MPSMAX 4, PMRS, CMBS, CRMS = 01b
  wire [31:0] cap_lo = (MQES & 32'hffff) | ((CQR != 0) ? 32'h1_0000 : 32'h0) | (32'd1 << 24);
  wire [31:0] cap_hi = (DSTRD & 32'hf) | (32'd1 << 5) | (32'd4 << 20) | ((PMR_KIB != 0) ? (32'd1 << 24) : 32'd0) |
                       ((CMB_KIB != 0) ? (32'd1 << 25) : 32'd0) | (32'd1 << 27);

  // ---- queues
  reg [16:0] sq_size [0:NQ-1];
  reg [15:0] sq_head [0:NQ-1];
  reg [15:0] sq_tail [0:NQ-1];
  reg [63:0] sq_base [0:NQ-1];
  reg [15:0] sq_cq   [0:NQ-1];
  reg        sq_on   [0:NQ-1];
  reg        sq_dead [0:NQ-1];   // an invalid tail doorbell stopped the queue (Base 3.3.1.2)
  reg [16:0] cq_size [0:NQ-1];
  reg [15:0] cq_tail [0:NQ-1];
  reg [15:0] cq_head [0:NQ-1];
  reg [63:0] cq_base [0:NQ-1];
  reg        cq_phase [0:NQ-1];
  reg        cq_on   [0:NQ-1];
  reg        cq_ien  [0:NQ-1];
  reg [15:0] cq_iv   [0:NQ-1];
  reg [31:0] cq_agg  [0:NQ-1];   // completions aggregated since the last interrupt of the queue's vector

  // ---- features (Base 5.1.25)
  reg [31:0] f_arb, f_pow, f_temp, f_err, f_vwc, f_coal, f_wa, f_aec;
  reg [15:0] f_nsq, f_ncq;
  reg        f_nqset;
  reg        f_cd [0:NV-1];

  // ---- namespace 1: 1 MiB of data in 16-byte words, a written / deallocated map of 512-byte sectors, the LBA format
  reg [127:0] ram [0:65535];
  reg [2047:0] wmap;               // sector holds written data (0: reads as zeroes, DLFEAT = 001b)
  reg          fmt;                // LBA format 0: 512 B blocks, 1: 4 KiB blocks
  wire [3:0]   lbads_m9 = fmt ? 4'd3 : 4'd0;
  wire [4:0]   lbads = fmt ? 5'd12 : 5'd9;
  wire [63:0]  nsze = fmt ? 64'd256 : 64'd2048;
  reg [127:0]  dsm_buf [0:255];    // Dataset Management ranges

  // ---- asynchronous events, aborts, logs
  reg [15:0] aer_cid [0:3];
  reg [2:0]  aer_n;
  reg [31:0] ev_q [0:7];
  reg [3:0]  ev_wp, ev_rp;          // written by the register side, read by the engine
  wire [3:0] ev_n = ev_wp - ev_rp;
  reg [15:0] ab_cid [0:3];
  reg [15:0] ab_hd [0:3];
  reg [2:0]  ab_n;
  reg [63:0] errc_eng, errc_db;
  wire [63:0] errc = errc_eng + errc_db;
  reg [63:0] el_cnt [0:63];
  reg [15:0] el_sq [0:63];
  reg [15:0] el_cid [0:63];
  reg [15:0] el_st [0:63];
  reg [31:0] el_ns [0:63];
  reg [6:0]  el_n;
  reg [63:0] smart_r, smart_w;

  // ---- interrupts: MSI (interrupt status), MSI-X table / PBA / held messages / coalescing timers
  reg [31:0] is_reg;
  reg        irq_rc;               // re-evaluate the interrupt status
  reg [7:0]  msi_n;                // MSI messages owed
  reg        irq_active;
  reg [2:0]  irq_gap;
  reg [31:0] mx_lo [0:NV-1];
  reg [31:0] mx_hi [0:NV-1];
  reg [31:0] mx_dat [0:NV-1];
  reg        mx_msk [0:NV-1];
  reg [63:0] pba;
  reg [63:0] held;
  reg [NV-1:0] mx_go;              // a held message is due (unmasked)
  reg [NV-1:0] fire_req;           // an interrupt is due on the vector
  reg        tm_on [0:NV-1];
  reg [63:0] tm_at [0:NV-1];
  reg [31:0] mq_a [0:15];
  reg [31:0] mq_d [0:15];
  reg [4:0]  mq_wp, mq_rp;
  wire [4:0] mq_n = mq_wp - mq_rp;

  // ---- the DMA port: engine requests and MSI-X messages
  reg         dm_busy, port_eng, eng_req, eng_done, eng_we;
  reg [31:0]  eng_addr;
  reg [127:0] eng_wdata;
  reg [15:0]  eng_be;
  reg [2:0]   gap;
  reg [127:0] rd_data;

  // ---- engine
  localparam [5:0] S_IDLE = 0, S_FETCH = 1, S_FETCH_D = 2, S_EXEC = 3, S_DWAIT = 4, S_CPL = 5, S_CPL2 = 6, S_CPL_W = 7, S_X0 = 8,
                   S_PRP0 = 9, S_PRP1 = 10, S_PLIST = 11, S_PENT = 12, S_PENT_D = 13, S_PNXT_D = 14, S_GDESC = 15, S_GSEG = 16,
                   S_GSEG_D = 17, S_GDATA = 18, S_GEND = 19, S_R16A = 20, S_R16B = 21, S_R16C = 22, S_SEG = 23, S_SEG_D = 24,
                   S_XPASS = 25, S_POST = 26, S_DSM = 27, S_DSM_D = 28;
  // data transfer kinds: controller to host (namespace / generated structure), host to controller (namespace / compare / DSM ranges)
  localparam [2:0] K_ROUT = 0, K_SOUT = 1, K_RIN = 2, K_CMP = 3, K_DSM = 4;
  // generated structures
  localparam [3:0] SEL_CTRL = 0, SEL_NS1 = 1, SEL_ZERO = 2, SEL_LIST = 3, SEL_DESC = 4, SEL_CS = 5, SEL_LERR = 6, SEL_SMART = 7,
                   SEL_FW = 8, SEL_SUP = 9, SEL_CHG = 10, SEL_CE = 11, SEL_FE = 12;
  reg [5:0]   st, after;
  reg [15:0]  cur, rr;
  reg [1:0]   fb;
  reg [511:0] sqe;
  reg [10:0]  stat;
  reg [31:0]  dw0v;
  reg [15:0]  cpl_sq, cpl_cid, cpl_sqhd;
  reg         cpl_log;
  reg [2:0]   x_kind;
  reg [3:0]   x_sel;
  reg         x_pass, cmp_fail;
  reg [31:0]  x_len, x_rem, so, covered, x_sb;
  reg [19:0]  x_nsb;
  reg [63:0]  x_list, x_qa;
  reg [31:0]  x_k, x_take;
  reg [127:0] x_desc, x_next, x_e, r16_lo;
  reg         x_nv, x_last;
  reg [63:0]  x_sa, r16_a;
  reg [31:0]  x_sn, x_si;
  reg [5:0]   g_ret, r16_ret, seg_ret;
  reg [63:0]  seg_a;
  reg [31:0]  seg_n;
  reg         seg_bkt;
  reg [4:0]   seg_nb;
  reg [8:0]   x_nr;
  reg         x_ad;
  wire        to_host = (x_kind == K_ROUT || x_kind == K_SOUT);

  wire [7:0]  opc    = sqe[7:0];
  wire [1:0]  psdt   = sqe[15:14];
  wire [15:0] cid    = sqe[31:16];
  wire [31:0] nsid   = sqe[63:32];
  wire [63:0] prp1   = sqe[255:192];
  wire [63:0] prp2   = sqe[319:256];
  wire [31:0] cdw10  = sqe[351:320];
  wire [31:0] cdw11  = sqe[383:352];
  wire [31:0] cdw12  = sqe[415:384];
  wire [31:0] cdw13  = sqe[447:416];
  wire [31:0] cdw14  = sqe[479:448];

  function [16:0] q_next(input [15:0] v, input [16:0] size);
    begin q_next = ({1'b0, v} + 17'd1 >= size) ? 17'd0 : {1'b0, v} + 17'd1; end
  endfunction
  function [63:0] min64(input [63:0] a, input [63:0] b);
    begin min64 = (a < b) ? a : b; end
  endfunction
  // the 256 bit mask of the bytes of a 32-bit byte mask
  function [255:0] bits_of(input [31:0] bm);
    integer k;
    begin for (k = 0; k < 32; k = k + 1) bits_of[8*k +: 8] = bm[k] ? 8'hff : 8'h00; end
  endfunction

  // ================================================================================================================================
  // generated data structures
  // ================================================================================================================================
  localparam [8*8-1:0]  SN_S = "CARC0002";
  localparam [8*19-1:0] MN_S = "Carcilator NVMe ref";
  localparam [8*3-1:0]  FR_S = "1.0";
  localparam [8*28-1:0] NQN_S = "nqn.2026-12.io.carc:nvme-ref";
  // Identify Controller (Base Figure 338 / 312)
  function [7:0] ctrl_byte(input [11:0] a);
    begin
      ctrl_byte = 8'h00;
      if (a >= 12'd4 && a < 12'd24) ctrl_byte = (a < 12'd12) ? SN_S[8*(11 - a) +: 8] : 8'h20;          // SN
      else if (a >= 12'd24 && a < 12'd64) ctrl_byte = (a < 12'd43) ? MN_S[8*(42 - a) +: 8] : 8'h20;   // MN
      else if (a >= 12'd64 && a < 12'd72) ctrl_byte = (a < 12'd67) ? FR_S[8*(66 - a) +: 8] : 8'h20;   // FR
      else if (a >= 12'd768 && a < 12'd796) ctrl_byte = NQN_S[8*(795 - a) +: 8];                       // SUBNQN
      else case (a)
        12'd0, 12'd1, 12'd2, 12'd3: ctrl_byte = 8'h1d;   // VID, SSVID
        12'd72:  ctrl_byte = 8'd6;                         // RAB
        12'd77:  ctrl_byte = MDTS & 8'hff;                    // MDTS
        12'd81:  ctrl_byte = 8'h01;                        // VER 2.1.0 (0x00020100)
        12'd82:  ctrl_byte = 8'h02;
        12'd111: ctrl_byte = 8'd1;                         // CNTRLTYPE: I/O controller
        12'd256: ctrl_byte = 8'h02;                        // OACS: Format NVM
        12'd258: ctrl_byte = 8'd3;                         // ACL
        12'd259: ctrl_byte = 8'd3;                         // AERL
        12'd260: ctrl_byte = 8'h02;                        // FRMW: one slot
        12'd261: ctrl_byte = 8'h04;                        // LPA: extended data for Get Log Page (offset, NUMDU)
        12'd262: ctrl_byte = 8'd63;                        // ELPE
        12'd266: ctrl_byte = 8'h57;                        // WCTEMP 343 K
        12'd267: ctrl_byte = 8'h01;
        12'd268: ctrl_byte = 8'h66;                        // CCTEMP 358 K
        12'd269: ctrl_byte = 8'h01;
        12'd512: ctrl_byte = 8'h66;                        // SQES
        12'd513: ctrl_byte = 8'h44;                        // CQES
        12'd516: ctrl_byte = 8'd2;                         // NN
        12'd520: ctrl_byte = 8'h0d;                        // ONCS: Compare, Dataset Management, Write Zeroes
        12'd525: ctrl_byte = 8'd1;                         // VWC
        12'd536: ctrl_byte = 8'h02;                        // SGLS: SGLs with dword alignment
        12'd538: ctrl_byte = 8'h05;                        // SGLS: Bit Bucket (16), length larger than the data (18)
        default: ctrl_byte = 8'h00;
      endcase
    end
  endfunction
  // Identify Namespace of namespace 1 (NVM Command Set Figure 97)
  function [7:0] ns_byte(input [11:0] a, input f);
    begin
      case (a)
        12'd1, 12'd9, 12'd17: ns_byte = f ? 8'h01 : 8'h08;  // NSZE, NCAP, NUSE: 2048 (512 B) / 256 (4 KiB) blocks
        12'd25:  ns_byte = 8'd1;                            // NLBAF: two formats
        12'd26:  ns_byte = {7'd0, f};                       // FLBAS
        12'd33:  ns_byte = 8'h01;                           // DLFEAT: deallocated or unwritten blocks read as zeroes
        12'd120: ns_byte = 8'h01;                           // EUI64 0x0000c0de00000001 (little endian)
        12'd124: ns_byte = 8'hde;
        12'd125: ns_byte = 8'hc0;
        12'd130: ns_byte = 8'd9;                            // LBAF0: 2^9 bytes
        12'd134: ns_byte = 8'd12;                           // LBAF1: 2^12 bytes
        default: ns_byte = 8'h00;
      endcase
    end
  endfunction
  function [7:0] u64_byte(input [63:0] v, input [2:0] i);
    begin u64_byte = v[8*i +: 8]; end
  endfunction
  // the log pages without per-entry state (Base 5.1.12): SMART / Health, Firmware Slot, Supported Log Pages, Changed Attached Namespace
  // List, Commands Supported and Effects, Feature Identifiers Supported and Effects
  function [7:0] log_byte(input [3:0] sel, input [31:0] a, input [63:0] hr, input [63:0] hw, input [63:0] ec);
    begin
      log_byte = 8'h00;
      case (sel)
        SEL_SMART: if (a < 512) begin
          if (a == 1) log_byte = 8'h38;                   // composite temperature 312 K
          else if (a == 2) log_byte = 8'h01;
          else if (a == 3) log_byte = 8'd100;             // available spare
          else if (a == 4) log_byte = 8'd10;              // available spare threshold
          else if (a >= 64 && a < 72) log_byte = u64_byte(hr, a[2:0]);    // Host Read Commands
          else if (a >= 80 && a < 88) log_byte = u64_byte(hw, a[2:0]);    // Host Write Commands
          else if (a == 112) log_byte = 8'd1;             // power cycles
          else if (a >= 176 && a < 184) log_byte = u64_byte(ec, a[2:0]);  // number of error information log entries
        end
        SEL_FW: if (a == 0) log_byte = 8'd1; else if (a == 8) log_byte = "1"; else if (a == 9) log_byte = "."; else if (a == 10) log_byte = "0";
                else if (a > 10 && a < 16) log_byte = 8'h20;
        SEL_SUP: if (a == 4*0 || a == 4*1 || a == 4*2 || a == 4*3 || a == 4*4 || a == 4*5 || a == 4*'h12) log_byte = 8'd1;
        SEL_CHG: if (a == 0) log_byte = 8'd1;
        SEL_CE: begin
          // Admin: Delete / Create I/O SQ, Get Log Page, Delete / Create I/O CQ, Identify, Abort, Set / Get Features, AER, Format NVM
          // (LBCC); I/O (dword 256 + opcode): Flush, Write (LBCC), Read, Compare, Write Zeroes (LBCC), Dataset Management (LBCC)
          if (a[1:0] == 0) case (a[31:2])
            30'h00, 30'h01, 30'h02, 30'h04, 30'h05, 30'h06, 30'h08, 30'h09, 30'h0a, 30'h0c: log_byte = 8'd1;
            30'h80: log_byte = 8'd3;
            30'h100, 30'h102, 30'h105: log_byte = 8'd1;
            30'h101, 30'h108, 30'h109: log_byte = 8'd3;
            default: log_byte = 8'h00;
          endcase
        end
        SEL_FE: if (a[1:0] == 0 && (a[31:2] == 1 || a[31:2] == 2 || (a[31:2] >= 4 && a[31:2] <= 11))) log_byte = 8'd1;
        default: log_byte = 8'h00;
      endcase
    end
  endfunction

  // the 16 bytes of the data stream at offset `so` of the current transfer
  reg [127:0] src16, sb16, ramsrc, d0, d1;
  reg [19:0]  nsa;
  reg [15:0]  w0, w1;
  reg [31:0]  bi;
  reg [7:0]   bb;
  integer     k, ei;
  always @* begin
    nsa = x_nsb + so[19:0];
    w0 = nsa[19:4]; w1 = w0 + 16'd1;
    d0 = wmap[w0[15:5]] ? ram[w0] : 128'd0;
    d1 = wmap[w1[15:5]] ? ram[w1] : 128'd0;
    ramsrc = ({d1, d0} >> {nsa[3:0], 3'b000});
    for (k = 0; k < 16; k = k + 1) begin
      bi = x_sb + so + k;
      case (x_sel)
        SEL_CTRL: bb = ctrl_byte(bi[11:0]);
        SEL_NS1:  bb = ns_byte(bi[11:0], fmt);
        SEL_LIST: bb = (bi == 0) ? 8'd1 : 8'd0;
        SEL_CS:   bb = (bi == 0) ? 8'd1 : 8'd0;
        SEL_DESC: bb = (bi == 0) ? 8'd1 : (bi == 1) ? 8'd8 : (bi == 4) ? 8'h01 : (bi == 8) ? 8'hde : (bi == 9) ? 8'hc0 : 8'd0;
        SEL_LERR: begin
          // Error Information log entries (Base Figure 205), newest first
          bb = 8'd0;
          ei = bi[11:6];
          if (bi < 4096 && ei < el_n) begin
            case (bi[5:0])
              6'd0, 6'd1, 6'd2, 6'd3, 6'd4, 6'd5, 6'd6, 6'd7: bb = el_cnt[ei][8*bi[2:0] +: 8];
              6'd8:  bb = el_sq[ei][7:0];   6'd9:  bb = el_sq[ei][15:8];
              6'd10: bb = el_cid[ei][7:0];  6'd11: bb = el_cid[ei][15:8];
              6'd12: bb = el_st[ei][7:0];   6'd13: bb = el_st[ei][15:8];
              6'd24: bb = el_ns[ei][7:0];   6'd25: bb = el_ns[ei][15:8]; 6'd26: bb = el_ns[ei][23:16]; 6'd27: bb = el_ns[ei][31:24];
              default: bb = 8'd0;
            endcase
          end
        end
        SEL_ZERO: bb = 8'd0;
        default: bb = log_byte(x_sel, bi, smart_r, smart_w, errc);
      endcase
      sb16[8*k +: 8] = bb;
    end
    src16 = (x_kind == K_SOUT) ? sb16 : ramsrc;
  end

  // ================================================================================================================================
  // arbitration: a Submission Queue has work when it holds entries, is not stopped and its Completion Queue has room (Base 3.3.1.2.1);
  // round robin from the queue after `rr`
  // ================================================================================================================================
  reg [NQ-1:0] has;
  reg          pick_ok;
  reg [15:0]   pick_q;
  integer      h, pj, cqx;
  always @* begin
    for (h = 0; h < NQ; h = h + 1) begin
      cqx = sq_cq[h];
      has[h] = sq_on[h] && !sq_dead[h] && sq_head[h] != sq_tail[h] &&
               !(cqx < NQ && cq_on[cqx] && q_next(cq_tail[cqx], cq_size[cqx]) == {1'b0, cq_head[cqx]});
    end
    pick_ok = 0; pick_q = 0;
    for (pj = 1; pj <= NQ; pj = pj + 1)
      if (!pick_ok && has[(rr + pj) % NQ]) begin pick_ok = 1; pick_q = (rr + pj) % NQ; end
  end
  // the interrupt status (Transport 3.5.1): a vector is pending while a Completion Queue with interrupts enabled that uses it holds
  // entries the host has not acknowledged, and INTMS does not mask it
  reg [31:0] is_now;
  integer    iq;
  always @* begin
    is_now = 32'd0;
    for (iq = 0; iq < NQ; iq = iq + 1)
      if (cq_on[iq] && cq_ien[iq] && cq_tail[iq] != cq_head[iq] && cq_iv[iq] < 32) is_now[cq_iv[iq]] = 1'b1;
    is_now = is_now & ~intms;
  end

  wire [15:0] cpl_cq = (cpl_sq < NQ) ? sq_cq[cpl_sq] : 16'd0;
  wire [31:0] sq_ent_addr = sq_base[cur][31:0] + ({16'd0, sq_head[cur]} << 6);
  wire [31:0] cq_ent_addr = cq_base[cpl_cq][31:0] + ({16'd0, cq_tail[cpl_cq]} << 4);
  wire [127:0] cqe_word = {4'd0, stat[10:8], stat[7:0], cq_phase[cpl_cq], cpl_cid, cpl_sq, cpl_sqhd, 32'd0, dw0v};

  // ---- register read values (Base 3.1.4)
  wire [23:0] ra = {rb_addr[23:2], 2'b00};
  reg [31:0] rd_val;
  integer    mxe;
  always @* begin
    rd_val = 32'd0;
    mxe = (ra - 24'h4000) >> 4;
    if (MSIX != 0 && ra >= 24'h4000 && ra < 24'h4000 + 16 * NV) begin
      case (ra[3:2])
        2'd0: rd_val = mx_lo[mxe];
        2'd1: rd_val = mx_hi[mxe];
        2'd2: rd_val = mx_dat[mxe];
        default: rd_val = {31'd0, mx_msk[mxe]};
      endcase
    end else case (ra)
      24'h0000: rd_val = cap_lo;
      24'h0004: rd_val = cap_hi;
      24'h0008: rd_val = 32'h0002_0100;
      24'h000c, 24'h0010: rd_val = intms;
      24'h0014: rd_val = cc;
      24'h001c: rd_val = {28'd0, shst, 1'b0, rdy};
      24'h0024: rd_val = aqa;
      24'h0028: rd_val = asq[31:0];
      24'h002c: rd_val = asq[63:32];
      24'h0030: rd_val = acq[31:0];
      24'h0034: rd_val = acq[63:32];
      24'h0068: rd_val = 32'd1;          // CRTO: CRWMT = CAP.TO (CAP.CRMS.CRWMS = 1), CRIMT = 0
      default: begin
        if (MSIX != 0 && ra >= 24'h3000 && ra < 24'h3000 + 8 * ((NV + 63) / 64)) rd_val = ra[2] ? pba[63:32] : pba[31:0];
        else if (ra >= 24'h1000) rd_val = 32'd0;
        else if (ra >= 24'h0f00 && ra < 24'h0f10) rd_val = hooks[ra[3:2]];
      end
    endcase
  end
  wire [31:0] be_mask = {{8{rb_be[3]}}, {8{rb_be[2]}}, {8{rb_be[1]}}, {8{rb_be[0]}}};
  wire [31:0] wv = (rd_val & ~be_mask) | (rb_wdata & be_mask);
  // doorbell decode
  wire [23:0] db_rel = ra - 24'h1000;
  wire        db_hit = ra >= 24'h1000 && (db_rel & ((24'd4 << DSTRD) - 24'd1)) == 24'd0;
  wire [23:0] db_idx = db_rel >> (DSTRD + 2);
  wire [22:0] db_q = db_idx[23:1];

  // engine DMA requests (the port issues them)
  task automatic dma_rd(input [31:0] a, input [5:0] nxt);
    begin eng_req <= 1; eng_we <= 0; eng_addr <= a; eng_be <= 16'hffff; after <= nxt; st <= S_DWAIT; end
  endtask
  task automatic dma_wr(input [31:0] a, input [127:0] d, input [15:0] be, input [5:0] nxt);
    begin eng_req <= 1; eng_we <= 1; eng_addr <= a; eng_wdata <= d; eng_be <= be; after <= nxt; st <= S_DWAIT; end
  endtask
  // one piece of the data buffer: moved in the transfer pass, only accounted for in the validating pass
  task automatic seg_go(input [63:0] a, input [31:0] n, input b, input [5:0] r);
    begin seg_a <= a; seg_n <= n; seg_bkt <= b; seg_ret <= r; st <= x_pass ? S_SEG : r; end
  endtask
  task automatic x_err(input [10:0] code);
    begin stat = code; st <= S_CPL; end
  endtask

  // ================================================================================================================================
  // the clocked logic
  // ================================================================================================================================
  reg         rb_busy;
  integer     i, j, v, q;
  reg [63:0]  t64, n64, e64, a64;
  reg [64:0]  t65;
  reg [31:0]  t32, n32, agg_sum;
  reg [15:0]  qid, qsz, iv16;
  reg         found;
  reg [255:0] wide, bm;
  reg [127:0] dal;
  reg [31:0]  bmask;
  reg [16:0]  hn;
  reg [7:0]   msi_next;
  always @(posedge clk) begin
    if (!rstn) begin
      now <= 0; cc <= 0; rdy <= 0; shst <= 0; aqa <= 0; intms <= 0; asq <= 0; acq <= 0; rdy_cnt <= 0; rdy_to <= 0; shn_cnt <= 0;
      for (i = 0; i < 4; i = i + 1) begin hooks[i] <= 0; aer_cid[i] <= 0; ab_cid[i] <= 0; ab_hd[i] <= 0; end
      for (i = 0; i < NQ; i = i + 1) begin
        sq_size[i] <= 0; sq_head[i] <= 0; sq_tail[i] <= 0; sq_base[i] <= 0; sq_cq[i] <= 0; sq_on[i] <= 0; sq_dead[i] <= 0;
        cq_size[i] <= 0; cq_tail[i] <= 0; cq_head[i] <= 0; cq_base[i] <= 0; cq_phase[i] <= 1; cq_on[i] <= 0; cq_ien[i] <= 0;
        cq_iv[i] <= 0; cq_agg[i] <= 0;
      end
      f_arb <= 0; f_pow <= 0; f_temp <= 32'h0157; f_err <= 0; f_vwc <= 1; f_coal <= 0; f_wa <= 0; f_aec <= 0;
      f_nsq <= MAX_IOQ - 1; f_ncq <= MAX_IOQ - 1; f_nqset <= 0;
      for (i = 0; i < NV; i = i + 1) begin
        f_cd[i] <= 0; mx_lo[i] <= 0; mx_hi[i] <= 0; mx_dat[i] <= 0; mx_msk[i] <= 1; tm_on[i] <= 0; tm_at[i] <= 0;
      end
      wmap <= 0; fmt <= 0; aer_n <= 0; ev_wp <= 0; ev_rp <= 0; ab_n <= 0; errc_eng <= 0; errc_db <= 0; el_n <= 0;
      smart_r <= 0; smart_w <= 0; is_reg <= 0; irq_rc <= 0; msi_n <= 0; irq_active <= 0; irq_gap <= 0; irq <= 0;
      pba <= 0; held <= 0; mx_go <= 0; fire_req <= 0; mq_wp <= 0; mq_rp <= 0;
      dm_busy <= 0; port_eng <= 0; eng_req <= 0; eng_done <= 0; eng_we <= 0; eng_addr <= 0; eng_wdata <= 0; eng_be <= 0; gap <= 0;
      rd_data <= 0; dm_req <= 0; dm_we <= 0; dm_addr <= 0; dm_wdata <= 0; dm_be <= 0;
      st <= S_IDLE; after <= S_IDLE; cur <= 0; rr <= 0; fb <= 0; sqe <= 0; stat <= 0; dw0v <= 0; cpl_sq <= 0; cpl_cid <= 0;
      cpl_sqhd <= 0; cpl_log <= 0; x_kind <= 0; x_sel <= 0; x_pass <= 0; cmp_fail <= 0; x_len <= 0; x_rem <= 0; so <= 0;
      covered <= 0; x_sb <= 0; x_nsb <= 0; x_list <= 0; x_qa <= 0; x_k <= 0; x_take <= 0; x_desc <= 0; x_next <= 0; x_e <= 0;
      r16_lo <= 0; x_nv <= 0; x_last <= 0; x_sa <= 0; r16_a <= 0; x_sn <= 0; x_si <= 0; g_ret <= 0; r16_ret <= 0; seg_ret <= 0;
      seg_a <= 0; seg_n <= 0; seg_bkt <= 0; seg_nb <= 0; x_nr <= 0; x_ad <= 0;
      rb_ack <= 0; rb_rdata <= 0; rb_busy <= 0;
    end else begin
      now <= now + 64'd1;
      rb_ack <= 0;
      // ---- CSTS.RDY and CSTS.SHST timing (rdy 40 clocks, shutdown 30 clocks: defined here, within CAP.TO)
      if (rdy_cnt != 0) begin
        rdy_cnt <= rdy_cnt - 1;
        if (rdy_cnt == 1) rdy <= rdy_to;
      end
      if (shn_cnt != 0) begin
        shn_cnt <= shn_cnt - 1;
        if (shn_cnt == 1) shst <= 2;
      end

      // ---- MSI: one message whenever the interrupt status gains a vector, or loses one while others stay pending (Transport 3.5.1)
      msi_next = msi_n;
      if (irq_rc) begin
        irq_rc <= 0;
        if (is_now != 0 && ((is_now & ~is_reg) != 0 || (is_reg & ~is_now) != 0)) msi_next = msi_next + 8'd1;
        is_reg <= is_now;
      end
      // the request to the bridge: level until its ack, then a gap; a masked vector sends nothing (its messages are dropped, the
      // status stays and re-raises a message when INTMC unmasks it)
      if (irq_active && irq_ack) begin irq_active <= 0; irq_gap <= 3; if (msi_next != 0) msi_next = msi_next - 8'd1; end
      else if (irq_gap != 0) irq_gap <= irq_gap - 1;
      else if (!irq_active) begin
        if (intms[0]) msi_next = 0;
        else if (msi_next != 0) irq_active <= 1;
      end
      msi_n <= (MSIX != 0) ? 8'd0 : msi_next;
      irq <= (MSIX != 0) ? 1'b0 : irq_active;

      // ---- MSI-X: held messages that became due, interrupts that are due (sent, or held by the mask bit: PBA), coalescing timers
      if (MSIX != 0) begin
        found = 0;
        for (v = 0; v < NV; v = v + 1) if (!found && mx_go[v]) begin
          found = 1; mx_go[v] <= 0;
          if ({mx_hi[v], mx_lo[v]} != 64'd0 && mq_n < 16) begin mq_a[mq_wp[3:0]] <= mx_lo[v]; mq_d[mq_wp[3:0]] <= mx_dat[v]; mq_wp <= mq_wp + 1; end
        end
        for (v = 0; v < NV; v = v + 1) if (!found && fire_req[v]) begin
          found = 1; fire_req[v] <= 0;
          if (mx_msk[v]) begin held[v] <= 1; pba[v] <= 1; end
          else if ({mx_hi[v], mx_lo[v]} != 64'd0 && mq_n < 16) begin mq_a[mq_wp[3:0]] <= mx_lo[v]; mq_d[mq_wp[3:0]] <= mx_dat[v]; mq_wp <= mq_wp + 1; end
        end
        for (v = 0; v < NV; v = v + 1) if (tm_on[v] && now >= tm_at[v]) begin
          tm_on[v] <= 0;
          for (q = 0; q < NQ; q = q + 1) if (cq_iv[q] == v) cq_agg[q] <= 0;
          fire_req[v] <= 1;
        end
      end

      // ---- the DMA port: one request at a time, ack ends it, then a gap cycle; MSI-X messages go first
      if (dm_busy) begin
        if (dm_ack) begin
          dm_req <= 0; dm_busy <= 0; gap <= 1;
          if (port_eng) begin rd_data <= dm_rdata; eng_done <= 1; end
        end
      end else if (gap != 0) gap <= gap - 1;
      else if (mq_n != 0) begin
        dm_req <= 1; dm_we <= 1; dm_busy <= 1; port_eng <= 0;
        dm_addr <= {mq_a[mq_rp[3:0]][31:4], 4'd0};
        dm_wdata <= {96'd0, mq_d[mq_rp[3:0]]} << {mq_a[mq_rp[3:0]][3:0], 3'b000};
        dm_be <= 16'h000f << mq_a[mq_rp[3:0]][3:0];
        mq_rp <= mq_rp + 1;
      end else if (eng_req) begin
        dm_req <= 1; dm_we <= eng_we; dm_addr <= eng_addr; dm_wdata <= eng_wdata; dm_be <= eng_be; dm_busy <= 1; port_eng <= 1;
        eng_req <= 0;
      end

      // ============================================================================================================================
      // the engine
      // ============================================================================================================================
      case (st)
        S_IDLE: begin
          if (ab_n != 0) begin
            // the command an Abort named completes with Command Abort Requested (Base 5.1.1)
            cpl_sq <= 0; cpl_cid <= ab_cid[0]; cpl_sqhd <= ab_hd[0]; stat = ST_ABORT_REQ; dw0v = 0; cpl_log <= 0;
            for (i = 0; i < 3; i = i + 1) begin ab_cid[i] <= ab_cid[i+1]; ab_hd[i] <= ab_hd[i+1]; end
            ab_n <= ab_n - 1; st <= S_CPL2;
          end else if (aer_n != 0 && ev_n != 0 && cc[0]) begin
            // an asynchronous event completes the oldest outstanding Asynchronous Event Request (Base 5.1.2)
            cpl_sq <= 0; cpl_cid <= aer_cid[0]; cpl_sqhd <= sq_head[0]; stat = ST_OK; dw0v = ev_q[ev_rp[2:0]]; cpl_log <= 0;
            for (i = 0; i < 3; i = i + 1) aer_cid[i] <= aer_cid[i+1];
            aer_n <= aer_n - 1; ev_rp <= ev_rp + 1; st <= S_CPL2;
          end else if (running && pick_ok) begin cur <= pick_q; rr <= pick_q; fb <= 0; st <= S_FETCH; end
        end
        S_FETCH: dma_rd(sq_ent_addr + {26'd0, fb, 4'd0}, S_FETCH_D);
        S_FETCH_D: begin
          sqe[128*fb +: 128] <= rd_data;
          if (fb == 3) begin
            hn = q_next(sq_head[cur], sq_size[cur]);
            cpl_sqhd <= hn[15:0]; sq_head[cur] <= hn[15:0]; cpl_sq <= cur;
            st <= S_EXEC;
          end else begin fb <= fb + 1; st <= S_FETCH; end
        end
        S_DWAIT: if (eng_done) begin eng_done <= 0; st <= after; end

        // ---------------------------------------------------------------------------------------------------------------------------
        S_EXEC: begin
          cpl_cid <= cid; cpl_log <= 1;
          stat = ST_OK; dw0v = 32'd0; x_pass <= 0; cmp_fail <= 0; x_sb <= 0; x_nsb <= 0;
          st <= S_CPL;
          if (cur == 0) begin
            case (opc)
              8'h06: begin  // Identify (Base 5.1.13)
                x_kind <= K_SOUT; x_len <= 32'd4096;
                case (cdw10[7:0])
                  8'h00: if (nsid == 0 || (nsid > 2 && nsid != 32'hffff_ffff)) stat = ST_INV_NS;
                         else begin x_sel <= (nsid == 1) ? SEL_NS1 : SEL_ZERO; st <= S_X0; end
                  8'h01: begin x_sel <= SEL_CTRL; st <= S_X0; end
                  8'h02, 8'h10: if (nsid >= 32'hffff_fffe) stat = ST_INV_FIELD;
                         else begin x_sel <= (nsid == 0) ? SEL_LIST : SEL_ZERO; st <= S_X0; end
                  8'h03: if (nsid != 1) stat = ST_INV_NS; else begin x_sel <= SEL_DESC; st <= S_X0; end
                  8'h05, 8'h11: if (cdw10[7:0] == 8'h05 && cdw11[31:24] != 0) stat = ST_INV_FIELD;
                         else if (nsid == 0 || nsid > 2) stat = ST_INV_NS;
                         else begin x_sel <= (cdw10[7:0] == 8'h11 && nsid == 1) ? SEL_NS1 : SEL_ZERO; st <= S_X0; end
                  8'h06: if (cdw11[31:24] != 0) stat = ST_INV_FIELD; else begin x_sel <= SEL_ZERO; st <= S_X0; end
                  8'h07: if (cdw11[31:24] != 0) stat = ST_INV_FIELD;
                         else if (nsid >= 32'hffff_fffe) stat = ST_INV_FIELD;
                         else begin x_sel <= (nsid == 0) ? SEL_LIST : SEL_ZERO; st <= S_X0; end
                  8'h08: if (nsid == 0 || (nsid > 2 && nsid != 32'hffff_ffff)) stat = ST_INV_NS;
                         else begin x_sel <= SEL_ZERO; st <= S_X0; end
                  8'h12, 8'h13: begin x_sel <= SEL_CS; st <= S_X0; end
                  default: stat = ST_INV_FIELD;
                endcase
              end
              8'h05: begin  // Create I/O Completion Queue (Base 5.2.2)
                qid = cdw10[15:0]; qsz = cdw10[31:16]; iv16 = cdw11[31:16];
                if (qid == 0 || {16'd0, qid} > {16'd0, f_ncq} + 1 || (qid < NQ && cq_on[qid])) stat = ST_INV_QID;
                else if (qsz == 0 || qsz > MQES || cc[23:20] != 4'd4) stat = ST_INV_QSIZE;
                else if (iv16 >= NV) stat = ST_INV_IV;
                else if (!cdw11[0] && CQR != 0) stat = ST_INV_FIELD;
                else if ((prp1 & pmask) != 0) stat = ST_PRP_OFF;
                else if (!cdw11[0]) stat = ST_INV_FIELD;   // non-contiguous queues: not in this controller
                else if (qid > MAX_IOQ) stat = ST_INV_QID;
                else begin
                  cq_on[qid] <= 1; cq_base[qid] <= prp1; cq_size[qid] <= {1'b0, qsz} + 17'd1; cq_tail[qid] <= 0; cq_head[qid] <= 0;
                  cq_phase[qid] <= 1; cq_ien[qid] <= cdw11[1]; cq_iv[qid] <= iv16; cq_agg[qid] <= 0;
                end
              end
              8'h01: begin  // Create I/O Submission Queue (Base 5.2.3)
                qid = cdw10[15:0]; qsz = cdw10[31:16]; iv16 = cdw11[31:16];
                if (qid == 0 || {16'd0, qid} > {16'd0, f_nsq} + 1 || (qid < NQ && sq_on[qid])) stat = ST_INV_QID;
                else if (iv16 == 0 || {16'd0, iv16} > {16'd0, f_ncq} + 1) stat = ST_INV_QID;
                else if (!(iv16 < NQ && cq_on[iv16])) stat = ST_CQ_INVALID;
                else if (qsz == 0 || qsz > MQES || cc[19:16] != 4'd6) stat = ST_INV_QSIZE;
                else if (!cdw11[0] && CQR != 0) stat = ST_INV_FIELD;
                else if ((prp1 & pmask) != 0) stat = ST_PRP_OFF;
                else if (!cdw11[0]) stat = ST_INV_FIELD;
                else if (qid > MAX_IOQ) stat = ST_INV_QID;
                else begin
                  sq_on[qid] <= 1; sq_dead[qid] <= 0; sq_base[qid] <= prp1; sq_size[qid] <= {1'b0, qsz} + 17'd1; sq_head[qid] <= 0;
                  sq_tail[qid] <= 0; sq_cq[qid] <= iv16;
                end
              end
              8'h04: begin  // Delete I/O Completion Queue (Base 5.2.4)
                qid = cdw10[15:0];
                found = 0;
                for (q = 0; q < NQ; q = q + 1) if (sq_on[q] && sq_cq[q] == qid) found = 1;
                if (qid == 0 || !(qid < NQ && cq_on[qid])) stat = ST_INV_QID;
                else if (found) stat = ST_INV_QDEL;
                else begin cq_on[qid] <= 0; irq_rc <= 1; end
              end
              8'h00: begin  // Delete I/O Submission Queue (Base 5.2.5)
                qid = cdw10[15:0];
                if (qid == 0 || !(qid < NQ && sq_on[qid])) stat = ST_INV_QID;
                else sq_on[qid] <= 0;
              end
              8'h09: begin  // Set Features (Base 5.1.25)
                if (!(cdw10[7:0] == 8'h01 || cdw10[7:0] == 8'h02 || (cdw10[7:0] >= 8'h04 && cdw10[7:0] <= 8'h0b))) stat = ST_INV_FIELD;
                else if (cdw10[31]) stat = ST_NOT_SAVEABLE;
                else case (cdw10[7:0])
                  8'h01: f_arb <= cdw11;
                  8'h02: if (cdw11[4:0] != 0) stat = ST_INV_FIELD; else f_pow <= cdw11;   // one power state
                  8'h04: f_temp <= cdw11 & 32'h03ff_ffff;
                  8'h05: f_err <= cdw11 & 32'h0001_ffff;
                  8'h06: f_vwc <= {31'd0, cdw11[0]};
                  8'h07: begin
                    found = 0;
                    for (q = 1; q < NQ; q = q + 1) if (sq_on[q] || cq_on[q]) found = 1;
                    if (cdw11[15:0] == 16'hffff || cdw11[31:16] == 16'hffff) stat = ST_INV_FIELD;
                    else if (found) stat = ST_SEQ_ERR;
                    else begin
                      if (!f_nqset) begin
                        qid = (cdw11[15:0] > MAX_IOQ - 1) ? MAX_IOQ - 1 : cdw11[15:0];
                        qsz = (cdw11[31:16] > MAX_IOQ - 1) ? MAX_IOQ - 1 : cdw11[31:16];
                        f_nsq <= qid; f_ncq <= qsz; f_nqset <= 1;
                      end else begin qid = f_nsq; qsz = f_ncq; end
                      dw0v = {qsz, qid};
                    end
                  end
                  8'h08: f_coal <= cdw11 & 32'h0000_ffff;
                  8'h09: if (cdw11[15:0] >= NV) stat = ST_INV_FIELD; else f_cd[cdw11[15:0]] <= cdw11[16];
                  8'h0a: f_wa <= {31'd0, cdw11[0]};
                  default: f_aec <= cdw11;
                endcase
              end
              8'h0a: begin  // Get Features
                if (!(cdw10[7:0] == 8'h01 || cdw10[7:0] == 8'h02 || (cdw10[7:0] >= 8'h04 && cdw10[7:0] <= 8'h0b))) stat = ST_INV_FIELD;
                else case (cdw10[10:8])
                  3'd0: case (cdw10[7:0])
                    8'h01: dw0v = f_arb;
                    8'h02: dw0v = f_pow;
                    8'h04: dw0v = f_temp;
                    8'h05: dw0v = f_err;
                    8'h06: dw0v = f_vwc;
                    8'h07: dw0v = {f_ncq, f_nsq};
                    8'h08: dw0v = f_coal;
                    8'h09: if (cdw11[15:0] >= NV) stat = ST_INV_FIELD; else dw0v = {15'd0, f_cd[cdw11[15:0]], cdw11[15:0]};
                    8'h0a: dw0v = f_wa;
                    default: dw0v = f_aec;
                  endcase
                  // default values
                  3'd1: dw0v = (cdw10[7:0] == 8'h06) ? 32'd1 : (cdw10[7:0] == 8'h04) ? 32'h0157 :
                               (cdw10[7:0] == 8'h07) ? (((MAX_IOQ - 1) << 16) | (MAX_IOQ - 1)) : 32'd0;
                  // supported capabilities: changeable; Number of Queues is not changeable once set (no capability bits)
                  3'd3: dw0v = (cdw10[7:0] == 8'h07) ? 32'd0 : 32'd4;
                  default: stat = ST_INV_FIELD;
                endcase
              end
              8'h02: begin  // Get Log Page (Base 5.1.12)
                t65 = {32'd0, cdw11[15:0], cdw10[31:16]} + 65'd1;      // NUMD
                a64 = {cdw13, cdw12};                                    // LPO
                case (cdw10[7:0])
                  8'h01: begin x_sel <= SEL_LERR; n64 = 4096; end
                  8'h02: begin x_sel <= SEL_SMART; n64 = 512; end
                  8'h03: begin x_sel <= SEL_FW; n64 = 512; end
                  8'h00: begin x_sel <= SEL_SUP; n64 = 4096; end
                  8'h04: begin x_sel <= SEL_CHG; n64 = 4096; end
                  8'h05: begin x_sel <= SEL_CE; n64 = 4096; end
                  8'h12: begin x_sel <= SEL_FE; n64 = 4096; end
                  default: n64 = 0;
                endcase
                if (n64 == 0) stat = ST_INV_LOG;
                else if (cdw14[23]) stat = ST_INV_FIELD;            // index offset: not supported
                else if (a64 > n64) stat = ST_INV_FIELD;
                else if ((t65 << 2) > 65'h10_0000) stat = ST_INV_FIELD;
                else begin x_kind <= K_SOUT; x_len <= t65[29:0] << 2; x_sb <= {a64[31:2], 2'b00}; st <= S_X0; end
              end
              8'h08: begin  // Abort (Base 5.1.1): only an Asynchronous Event Request stays outstanding long enough to be aborted
                qid = cdw10[15:0];
                if (!(qid < NQ && sq_on[qid])) stat = ST_INV_QID;
                else begin
                  found = 0;
                  for (i = 0; i < 4; i = i + 1)
                    if (!found && qid == 0 && i < aer_n && aer_cid[i] == cdw10[31:16]) begin
                      found = 1;
                      for (j = i; j < 3; j = j + 1) aer_cid[j] <= aer_cid[j+1];
                    end
                  if (found) begin
                    aer_n <= aer_n - 1; ab_cid[ab_n] <= cdw10[31:16]; ab_hd[ab_n] <= sq_head[0]; ab_n <= ab_n + 1; dw0v = 32'd0;
                  end else dw0v = 32'd1;
                end
              end
              8'h0c: begin  // Asynchronous Event Request (Base 5.1.2): AERL = 3
                if (aer_n >= 4) stat = ST_AER_LIMIT;
                else begin aer_cid[aer_n] <= cid; aer_n <= aer_n + 1; st <= S_IDLE; end
              end
              8'h80: begin  // Format NVM (NVM Command Set 4.1.2)
                if (nsid != 1 && nsid != 32'hffff_ffff) stat = ST_INV_NS;
                else if (cdw10[3:0] >= 2) stat = ST_INV_FMT;
                else begin fmt <= cdw10[0]; wmap <= 0; end
              end
              default: stat = ST_INV_OPC;
            endcase
          end else begin
            case (opc)
              8'h00: if (nsid != 1 && nsid != 32'hffff_ffff) stat = ST_INV_NS;   // Flush
              8'h01, 8'h02, 8'h05, 8'h08, 8'h09: begin
                t64 = {cdw11, cdw10};                                          // SLBA
                n64 = {48'd0, cdw12[15:0]} + 64'd1;                            // NLB
                if (nsid != 1) stat = ST_INV_NS;
                else if (opc == 8'h09) begin
                  // Dataset Management (NVM 3.3.3): NR + 1 ranges of 16 bytes
                  x_nr <= {1'b0, cdw10[7:0]} + 9'd1; x_ad <= cdw11[2]; x_kind <= K_DSM; x_len <= ({24'd0, cdw10[7:0]} + 32'd1) << 4;
                  st <= S_X0;
                end else if (opc != 8'h08 && MDTS != 0 && (n64 << lbads) > MDTS_BYTES) stat = ST_INV_FIELD;
                else if ({1'b0, t64} + {1'b0, n64} > {1'b0, nsze}) stat = ST_LBA_RANGE;
                else if (opc == 8'h08) begin
                  // Write Zeroes (NVM 3.3.8): the blocks read as zeroes, no data moves
                  t32 = t64[31:0] << lbads_m9; n32 = n64[31:0] << lbads_m9;
                  for (i = 0; i < 2048; i = i + 1) if (i >= t32 && i < t32 + n32) wmap[i] <= 1'b0;
                end else begin
                  x_kind <= (opc == 8'h02) ? K_ROUT : (opc == 8'h01) ? K_RIN : K_CMP;
                  x_nsb <= t64[19:0] << lbads; x_len <= n64[31:0] << lbads; st <= S_X0;
                end
              end
              default: stat = ST_INV_OPC;
            endcase
          end
        end

        // ---------------------------------------------------------------------------------------------------------------------------
        // data transfer: the data pointer is walked twice (x_pass 0 validates, 1 moves the data)
        S_X0: begin
          so <= 0; covered <= 0;
          if (psdt == 2'd1 || psdt == 2'd2) begin x_desc <= {prp2, prp1}; st <= S_GDESC; end
          else if (psdt != 0) x_err(ST_INV_FIELD);
          else st <= S_PRP0;
        end
        S_XPASS: if (!x_pass) begin x_pass <= 1; st <= S_X0; end else st <= S_POST;
        // ---- PRP (Base 4.3.1): PRP1 (dword aligned offset), PRP2 a page or a PRP List pointer, lists chained by their last entry
        S_PRP0: begin
          if (prp1[1:0] != 0) x_err(ST_PRP_OFF);
          else begin
            t64 = min64(pg - (prp1 & pmask), {32'd0, x_len});
            x_rem <= x_len - t64[31:0];
            seg_go(prp1, t64[31:0], 1'b0, S_PRP1);
          end
        end
        S_PRP1: begin
          if (x_rem == 0) st <= S_XPASS;
          else if ({32'd0, x_rem} <= pg) begin
            if ((prp2 & pmask) != 0 || prp2 == 0) x_err(ST_PRP_OFF);
            else begin x_rem <= 0; seg_go(prp2, x_rem, 1'b0, S_XPASS); end
          end else if (prp2[2:0] != 0) x_err(ST_PRP_OFF);
          else begin x_list <= prp2; st <= S_PLIST; end
        end
        S_PLIST: begin
          t64 = (pg - (x_list & pmask)) >> 3;                    // entries left in this list page
          n64 = ({32'd0, x_rem} + pmask) >> pshift;              // pages still needed
          x_take <= (n64 > t64) ? t64[31:0] - 32'd1 : n64[31:0];
          x_k <= 0; st <= S_PENT;
        end
        S_PENT: begin
          if (x_k < x_take) begin a64 = x_list + {x_k, 3'b000}; x_qa <= a64; dma_rd({a64[31:4], 4'd0}, S_PENT_D); end
          else if (x_rem != 0) begin a64 = x_list + {x_take, 3'b000}; x_qa <= a64; dma_rd({a64[31:4], 4'd0}, S_PNXT_D); end
          else st <= S_XPASS;
        end
        S_PENT_D: begin
          e64 = x_qa[3] ? rd_data[127:64] : rd_data[63:0];
          if ((e64 & pmask) != 0 || e64 == 0) x_err(ST_PRP_OFF);
          else begin
            t64 = min64({32'd0, x_rem}, pg);
            x_rem <= x_rem - t64[31:0]; x_k <= x_k + 1;
            seg_go(e64, t64[31:0], 1'b0, S_PENT);
          end
        end
        S_PNXT_D: begin
          e64 = x_qa[3] ? rd_data[127:64] : rd_data[63:0];
          if ((e64 & pmask) != 0 || e64 == 0) x_err(ST_PRP_OFF);
          else begin x_list <= e64; st <= S_PLIST; end
        end
        // ---- SGL (Base 4.3.2): a descriptor in the command, segments of descriptors, the last descriptor of a segment chains on
        S_GDESC: begin
          if (x_desc[127:124] == 4'd0 || x_desc[127:124] == 4'd1) begin x_e <= x_desc; g_ret <= S_GEND; st <= S_GDATA; end
          else if (x_desc[127:124] == 4'd2 || x_desc[127:124] == 4'd3) begin
            t65 = {1'b0, x_desc[63:0]} + {33'd0, x_desc[95:64]};
            if (x_desc[123:120] != 0) x_err(ST_SGL_TYPE);
            else if (x_desc[95:64] == 0 || x_desc[67:64] != 0) x_err(ST_SGL_SEG);
            else if (t65[64]) x_err(ST_SGL_LEN);
            else begin
              x_sa <= x_desc[63:0]; x_sn <= x_desc[95:64] >> 4; x_si <= 0; x_last <= (x_desc[127:124] == 4'd3); x_nv <= 0;
              st <= S_GSEG;
            end
          end else x_err(ST_SGL_TYPE);
        end
        S_GSEG: begin
          if (x_si < x_sn) begin r16_a <= x_sa + {28'd0, x_si, 4'd0}; r16_ret <= S_GSEG_D; st <= S_R16A; end
          else if (x_nv) begin x_desc <= x_next; st <= S_GDESC; end
          else st <= S_GEND;
        end
        S_GSEG_D: begin
          if (x_e[127:124] == 4'd2 || x_e[127:124] == 4'd3) begin
            if (x_si + 1 != x_sn) x_err(ST_SGL_SEG);            // a segment descriptor that is not the last of its segment
            else if (x_last) x_err(ST_SGL_SEG);                  // a segment descriptor in the last segment
            else begin x_next <= x_e; x_nv <= 1; x_si <= x_si + 1; st <= S_GSEG; end
          end else if (x_e[127:124] == 4'd0 || x_e[127:124] == 4'd1) begin x_si <= x_si + 1; g_ret <= S_GSEG; st <= S_GDATA; end
          else x_err(ST_SGL_TYPE);
        end
        // a Data Block or Bit Bucket descriptor; a Bit Bucket in a host-to-controller transfer has no effect
        S_GDATA: begin
          t65 = {1'b0, x_e[63:0]} + {33'd0, x_e[95:64]};
          if (x_e[123:120] != 0) x_err(ST_SGL_TYPE);
          else if (x_e[127:124] == 4'd0 && t65[64]) x_err(ST_SGL_LEN);
          else if (x_e[127:124] == 4'd0 && (x_e[1:0] != 0 || x_e[65:64] != 0)) x_err(ST_INV_FIELD);   // SGLS: dword alignment
          else if ((x_e[127:124] == 4'd0 || to_host) && covered < x_len) begin
            n32 = (x_len - covered < x_e[95:64]) ? x_len - covered : x_e[95:64];
            covered <= covered + n32;
            if (n32 != 0) seg_go(x_e[63:0], n32, x_e[127:124] == 4'd1, g_ret); else st <= g_ret;
          end else st <= g_ret;
        end
        S_GEND: if (covered < x_len) x_err(ST_SGL_LEN); else st <= S_XPASS;
        // ---- read 16 bytes at any address (one or two beats)
        S_R16A: dma_rd({r16_a[31:4], 4'd0}, S_R16B);
        S_R16B: begin
          if (r16_a[3:0] == 0) begin x_e <= rd_data; st <= r16_ret; end
          else begin r16_lo <= rd_data; dma_rd({r16_a[31:4], 4'd0} + 32'd16, S_R16C); end
        end
        S_R16C: begin x_e <= ({rd_data, r16_lo} >> {r16_a[3:0], 3'b000}); st <= r16_ret; end
        // ---- one piece of the data buffer: beats with byte enables through the byte-lane shifter
        S_SEG: begin
          if (seg_bkt) begin so <= so + seg_n; st <= seg_ret; end
          else if (seg_n == 0) st <= seg_ret;
          else begin
            n32 = 32'd16 - {28'd0, seg_a[3:0]};
            if (seg_n < n32) n32 = seg_n;
            seg_nb <= n32[4:0];
            bmask = ((32'd1 << n32) - 32'd1) << seg_a[3:0];
            if (to_host) dma_wr({seg_a[31:4], 4'd0}, src16 << {seg_a[3:0], 3'b000}, bmask[15:0], S_SEG_D);
            else dma_rd({seg_a[31:4], 4'd0}, S_SEG_D);
          end
        end
        S_SEG_D: begin
          if (!to_host) begin
            dal = rd_data >> {seg_a[3:0], 3'b000};
            bmask = (32'd1 << seg_nb) - 32'd1;
            if (x_kind == K_CMP) begin
              for (i = 0; i < 16; i = i + 1) if (bmask[i] && dal[8*i +: 8] != src16[8*i +: 8]) cmp_fail <= 1;
            end else begin
              t32 = (x_kind == K_DSM) ? so : {12'd0, x_nsb} + so;
              wide = {128'd0, dal} << {t32[3:0], 3'b000};
              bm = bits_of(bmask << t32[3:0]);
              if (x_kind == K_DSM) begin
                dsm_buf[t32[11:4]] <= (dsm_buf[t32[11:4]] & ~bm[127:0]) | (wide[127:0] & bm[127:0]);
                if (bm[255:128] != 0) dsm_buf[t32[11:4] + 8'd1] <= (dsm_buf[t32[11:4] + 8'd1] & ~bm[255:128]) | (wide[255:128] & bm[255:128]);
              end else begin
                ram[t32[19:4]] <= (ram[t32[19:4]] & ~bm[127:0]) | (wide[127:0] & bm[127:0]);
                if (bm[255:128] != 0) ram[t32[19:4] + 16'd1] <= (ram[t32[19:4] + 16'd1] & ~bm[255:128]) | (wide[255:128] & bm[255:128]);
              end
            end
          end
          seg_a <= seg_a + {59'd0, seg_nb}; so <= so + {27'd0, seg_nb}; seg_n <= seg_n - {27'd0, seg_nb}; st <= S_SEG;
        end
        // ---- after the transfer
        S_POST: begin
          st <= S_CPL;
          case (x_kind)
            K_ROUT: smart_r <= smart_r + 1;
            K_RIN: begin
              t32 = {12'd0, x_nsb} >> 9; n32 = x_len >> 9;
              for (i = 0; i < 2048; i = i + 1) if (i >= t32 && i < t32 + n32) wmap[i] <= 1'b1;
              smart_w <= smart_w + 1;
            end
            K_CMP: if (cmp_fail) stat = ST_CMP_FAIL; else smart_r <= smart_r + 1;
            K_DSM: begin x_k <= 0; st <= S_DSM; end
            default: ;
          endcase
        end
        // Dataset Management: every range inside the namespace, then deallocate (Context Attributes are ignored)
        S_DSM: begin
          if (x_k < x_nr) begin
            t65 = {1'b0, dsm_buf[x_k[7:0]][127:64]} + {33'd0, dsm_buf[x_k[7:0]][63:32]};
            if (t65 > {1'b0, nsze}) x_err(ST_LBA_RANGE); else x_k <= x_k + 1;
          end else if (x_ad) begin x_k <= 0; st <= S_DSM_D; end
          else st <= S_CPL;
        end
        S_DSM_D: begin
          if (x_k < x_nr) begin
            t32 = dsm_buf[x_k[7:0]][95:64] << lbads_m9; n32 = dsm_buf[x_k[7:0]][63:32] << lbads_m9;
            for (i = 0; i < 2048; i = i + 1) if (i >= t32 && i < t32 + n32) wmap[i] <= 1'b0;
            x_k <= x_k + 1;
          end else st <= S_CPL;
        end

        // ---------------------------------------------------------------------------------------------------------------------------
        // completion: the Error Information log entry of a failed command, then the completion queue entry (Base 4.2, Figure 96)
        S_CPL: begin
          if (cpl_log && stat != ST_OK) begin
            for (i = 63; i > 0; i = i - 1) begin
              el_cnt[i] <= el_cnt[i-1]; el_sq[i] <= el_sq[i-1]; el_cid[i] <= el_cid[i-1]; el_st[i] <= el_st[i-1]; el_ns[i] <= el_ns[i-1];
            end
            el_cnt[0] <= errc + 64'd1; el_sq[0] <= cpl_sq; el_cid[0] <= cpl_cid; el_st[0] <= {4'd0, stat, 1'b0}; el_ns[0] <= nsid;
            if (el_n < 64) el_n <= el_n + 1;
            errc_eng <= errc_eng + 1;
          end
          cpl_log <= 0;
          st <= S_CPL2;
        end
        S_CPL2: begin
          if (!cc[0] || !(cpl_cq < NQ && cq_on[cpl_cq])) st <= S_IDLE;          // the queue went away: nothing to post
          else if (q_next(cq_tail[cpl_cq], cq_size[cpl_cq]) != {1'b0, cq_head[cpl_cq]}) dma_wr(cq_ent_addr, cqe_word, 16'hffff, S_CPL_W);
        end
        S_CPL_W: begin
          st <= S_IDLE;
          if (cpl_cq < NQ && cq_on[cpl_cq]) begin
            hn = q_next(cq_tail[cpl_cq], cq_size[cpl_cq]);
            cq_tail[cpl_cq] <= hn[15:0];
            if (hn == 0) cq_phase[cpl_cq] <= ~cq_phase[cpl_cq];
            irq_rc <= 1;
            // MSI-X: the Admin queue, an error, CD or an aggregation time of 0 interrupt at once; otherwise the queue's vector
            // aggregates up to the threshold or the aggregation time (Base 5.1.25.2.2)
            if (MSIX != 0 && cq_ien[cpl_cq]) begin
              v = cq_iv[cpl_cq];
              if (cpl_cq == 0 || f_cd[v] || f_coal[15:8] == 0 || stat != ST_OK) fire_req[v] <= 1;
              else begin
                agg_sum = 32'd1;
                for (q = 0; q < NQ; q = q + 1) if (cq_on[q] && cq_iv[q] == v) agg_sum = agg_sum + cq_agg[q];
                if (agg_sum >= {24'd0, f_coal[7:0]} + 32'd1) begin
                  tm_on[v] <= 0;
                  for (q = 0; q < NQ; q = q + 1) if (cq_iv[q] == v) cq_agg[q] <= 0;
                  fire_req[v] <= 1;
                end else begin
                  cq_agg[cpl_cq] <= cq_agg[cpl_cq] + 1;
                  if (!tm_on[v]) begin tm_on[v] <= 1; tm_at[v] <= now + ({56'd0, f_coal[15:8]} << 4); end
                end
              end
            end
          end
        end
        default: st <= S_IDLE;
      endcase

      // ============================================================================================================================
      // the register bus (after the engine: a Controller Reset overrides what the engine does in the same clock)
      // ============================================================================================================================
      if (rb_busy) begin
        rb_busy <= 0;
      end else if (rb_req) begin
        rb_busy <= 1; rb_ack <= 1;
        if (!rb_we) rb_rdata <= rd_val;
        else begin
          if (MSIX != 0 && ra >= 24'h4000 && ra < 24'h4000 + 16 * NV) begin
            // MSI-X Table (Transport 1.4 3.5): unmasking a vector with a held message sends it and clears its PBA bit
            case (ra[3:2])
              2'd0: mx_lo[mxe] <= wv & ~32'd3;
              2'd1: mx_hi[mxe] <= wv;
              2'd2: mx_dat[mxe] <= wv;
              default: begin
                mx_msk[mxe] <= wv[0];
                if (mx_msk[mxe] && !wv[0] && held[mxe]) begin held[mxe] <= 0; pba[mxe] <= 0; mx_go[mxe] <= 1; end
              end
            endcase
          end else case (ra)
            24'h000c: begin intms <= intms | wv; irq_rc <= 1; end
            24'h0010: begin intms <= intms & ~wv; irq_rc <= 1; end
            24'h0014: begin
              cc <= wv & 32'h00ff_fff1;
              if (!cc[0] && wv[0]) begin
                // enable (Base 3.5.1): the Admin queues come into being from AQA, ASQ, ACQ
                shst <= 0; shn_cnt <= 0; rdy_cnt <= 8'd40; rdy_to <= 1;
                for (i = 0; i < NQ; i = i + 1) begin sq_on[i] <= 0; cq_on[i] <= 0; end
                sq_on[0] <= 1; sq_dead[0] <= 0; sq_base[0] <= asq; sq_size[0] <= {5'd0, aqa[11:0]} + 17'd1; sq_head[0] <= 0;
                sq_tail[0] <= 0; sq_cq[0] <= 0;
                cq_on[0] <= 1; cq_base[0] <= acq; cq_size[0] <= {5'd0, aqa[27:16]} + 17'd1; cq_tail[0] <= 0; cq_head[0] <= 0;
                cq_phase[0] <= 1; cq_ien[0] <= 1; cq_iv[0] <= 0; cq_agg[0] <= 0;
              end else if (cc[0] && !wv[0]) begin
                // Controller Reset (Base 3.7.2): queues deleted, features back to their defaults, outstanding AERs and pending
                // events dropped; RDY falls once the controller can be enabled again
                rdy_cnt <= 8'd40; rdy_to <= 0;
                for (i = 0; i < NQ; i = i + 1) begin
                  sq_on[i] <= 0; cq_on[i] <= 0; sq_head[i] <= 0; sq_tail[i] <= 0; cq_tail[i] <= 0; cq_head[i] <= 0; cq_phase[i] <= 1;
                  sq_dead[i] <= 0; cq_agg[i] <= 0;
                end
                f_arb <= 0; f_pow <= 0; f_temp <= 32'h0157; f_err <= 0; f_vwc <= 1; f_coal <= 0; f_wa <= 0; f_aec <= 0;
                f_nsq <= MAX_IOQ - 1; f_ncq <= MAX_IOQ - 1; f_nqset <= 0;
                for (i = 0; i < NV; i = i + 1) begin f_cd[i] <= 0; tm_on[i] <= 0; end
                aer_n <= 0; ev_rp <= ev_wp; ab_n <= 0; is_reg <= 0; msi_n <= 0; fire_req <= 0; irq_rc <= 0;
              end
              // shutdown notification (Base 3.6.1)
              if (wv[15:14] != 0 && wv[0] && cc[15:14] == 0 && (shst == 0 || (!cc[0] && wv[0]))) begin shst <= 1; shn_cnt <= 8'd30; end
            end
            24'h0024: aqa <= wv & 32'h0fff_0fff;
            24'h0028: asq[31:0] <= {wv[31:12], 12'd0};
            24'h002c: asq[63:32] <= wv;
            24'h0030: acq[31:0] <= {wv[31:12], 12'd0};
            24'h0034: acq[63:32] <= wv;
            default: begin
              if (MSIX != 0 && ra >= 24'h3000 && ra < 24'h3000 + 8 * ((NV + 63) / 64)) begin
                // the PBA is read-only
              end else if (db_hit) begin
                // doorbells (Transport 3.1.2): a value beyond the queue is an Invalid Doorbell Write Value error event
                if (db_q < NQ) begin
                  if (!db_idx[0]) begin
                    if (sq_on[db_q]) begin
                      if ({1'b0, wv[15:0]} >= sq_size[db_q]) begin
                        sq_dead[db_q] <= 1; errc_db <= errc_db + 1;
                        if (ev_n < 8) begin ev_q[ev_wp[2:0]] <= 32'h0001_0000; ev_wp <= ev_wp + 1; end
                      end else sq_tail[db_q] <= wv[15:0];
                    end
                  end else begin
                    if (cq_on[db_q]) begin
                      if ({1'b0, wv[15:0]} >= cq_size[db_q]) begin
                        errc_db <= errc_db + 1;
                        if (ev_n < 8) begin ev_q[ev_wp[2:0]] <= 32'h0001_0000; ev_wp <= ev_wp + 1; end
                      end else begin
                        cq_head[db_q] <= wv[15:0]; irq_rc <= 1;
                        // every posted entry acknowledged: the aggregation of the vector restarts
                        if (MSIX != 0 && wv[15:0] == cq_tail[db_q]) tm_on[cq_iv[db_q]] <= 0;
                      end
                    end
                  end
                end
              end else if (ra >= 24'h0f00 && ra < 24'h0f10) begin
                // test hooks (defined here): F00h = 1 a Namespace Attribute Changed notice (event type 2, log page 04h);
                // F04h = 1 a power cycle (nothing to lose without CMB / PMR)
                hooks[ra[3:2]] <= wv;
                if (ra == 24'h0f00 && wv == 1 && ev_n < 8) begin ev_q[ev_wp[2:0]] <= 32'h0004_0002; ev_wp <= ev_wp + 1; end
              end
            end
          endcase
        end
      end
    end
  end
endmodule
