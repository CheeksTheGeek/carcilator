// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SV reference NVMe controller, written from NVM Express Base 2.1, NVM Command Set 1.1 and NVMe over PCIe Transport 1.3 independently of the
// Rust model (crates/nvme), behind the simple register bus and 16-byte DMA bus of rtl/nvme_ref/axi_adapt.sv (same ports as the foreign
// module `nvme_user`).
//
// Implemented (the "ref" subset the host program runs with +NVME_SCEN=min): the controller properties (CAP, VS, INTMS, INTMC, CC with the enable /
// reset / shutdown handshakes of CSTS.RDY and CSTS.SHST, AQA, ASQ, ACQ, doorbells with stride 8), the Admin queue and four I/O queue pairs
// (Create / Delete I/O Submission / Completion Queue with their status codes; submission queue n posts to completion queue n), Identify
// (controller, namespace, active namespace list, namespace identification descriptors, I/O command set structures, CNS 08h),
// Set / Get Features (Temperature Threshold, Volatile Write Cache, Number of Queues), Abort, and the NVM commands Read, Write, Flush,
// Compare and Write Zeroes (ONCS reports exactly those two) on one namespace of 2048 blocks of 512 bytes with PRP entries and lists
// (4 KiB memory pages), completion queue entries with phase tag, one MSI vector.
// NOT implemented (the Rust model has them): SGLs, Dataset Management, Format NVM, Get Log Page, Asynchronous Event Request, non-contiguous
// queues, interrupt coalescing, MSI-X, CMB / PMR, memory pages other than 4 KiB.
module nvme_ref (
  input  wire         clk, input wire rstn,
  input  wire         rb_req, input wire rb_we, input wire [23:0] rb_addr, input wire [31:0] rb_wdata, input wire [3:0] rb_be,
  output reg          rb_ack, output reg [31:0] rb_rdata,
  output reg          dm_req, output reg dm_we, output reg [31:0] dm_addr, output reg [127:0] dm_wdata, output reg [15:0] dm_be,
  input  wire         dm_ack, input wire [127:0] dm_rdata,
  output reg          irq, input wire irq_ack
);
  // the register bus is 24 bits (BAR 0 up to 1 MiB, BAR 2 at 0x10_0000); this subset decodes the first 64 KiB of BAR 0 only
  wire [15:0] ra = (rb_addr[23:16] == 8'd0) ? rb_addr[15:0] : 16'hffff;
  // status as {SCT[2:0], SC[7:0]}
  localparam [10:0] ST_CMP_FAIL = 11'h285;
  localparam [10:0] ST_OK = 11'h000, ST_INV_OPC = 11'h001, ST_INV_FIELD = 11'h002, ST_SEQ_ERR = 11'h00c, ST_INV_NS = 11'h00b,
                    ST_PRP_OFF = 11'h013, ST_LBA_RANGE = 11'h080,
                    ST_CQ_INVALID = 11'h100, ST_INV_QID = 11'h101, ST_INV_QSIZE = 11'h102, ST_INV_IV = 11'h108, ST_INV_QDEL = 11'h10c,
                    ST_NOT_SAVEABLE = 11'h10d;

  // ---- properties
  reg [23:0] cc;
  reg        rdy;
  reg [1:0]  shst;
  reg [31:0] aqa, intms;
  reg [63:0] asq, acq;
  reg [7:0]  rdy_cnt;
  reg        rdy_to;
  reg [7:0]  shn_cnt;
  wire       running = cc[0] && rdy && shst == 0;
  // CAP: MQES 63, CQR, TO 1 (500 ms units), DSTRD 1, CSS = NCSS, MPSMIN 0, MPSMAX 4, CRMS = 01b
  wire [31:0] cap_lo = 32'd63 | (32'd1 << 16) | (32'd1 << 24);
  wire [31:0] cap_hi = 32'd1 | (32'd1 << 5) | (32'd4 << 20) | (32'd1 << 27);

  // ---- queues: index 0 = Admin, 1 .. 4 = the I/O pairs (submission queue n posts to completion queue n)
  reg [15:0] sq_size [0:4];
  reg [15:0] sq_head [0:4];
  reg [15:0] sq_tail [0:4];
  reg [63:0] sq_base [0:4];
  reg        sq_on   [0:4];
  reg [15:0] cq_size [0:4];
  reg [15:0] cq_tail [0:4];
  reg [15:0] cq_head [0:4];
  reg [63:0] cq_base [0:4];
  reg        cq_phase [0:4];
  reg        cq_on   [0:4];
  reg        cq_ien  [0:4];
  // features
  reg [25:0] f_temp;
  reg        f_vwc;
  reg        f_nq_set;

  // ---- identify data (Base 2.1 Figure 312 and the NVM Command Set Identify Namespace)
  function [7:0] ctrl_byte(input [11:0] a);
    begin
      case (a)
        12'd0, 12'd1, 12'd2, 12'd3: ctrl_byte = 8'h1d;
        12'd4: ctrl_byte = "C"; 12'd5: ctrl_byte = "A"; 12'd6: ctrl_byte = "R"; 12'd7: ctrl_byte = "C";
        12'd8: ctrl_byte = "0"; 12'd9: ctrl_byte = "0"; 12'd10: ctrl_byte = "0"; 12'd11: ctrl_byte = "2";
        12'd72: ctrl_byte = 8'd6;           // RAB
        12'd77: ctrl_byte = 8'd3;           // MDTS: 2^3 pages of 4 KiB = 32 KiB
        12'd81: ctrl_byte = 8'h01;          // VER 2.1.0 (0x00020100)
        12'd82: ctrl_byte = 8'h02;
        12'd258: ctrl_byte = 8'd3;          // ACL
        12'd259: ctrl_byte = 8'd3;          // AERL
        12'd260: ctrl_byte = 8'h02;         // FRMW
        12'd262: ctrl_byte = 8'd63;         // ELPE
        12'd266: ctrl_byte = 8'h57;
        12'd267: ctrl_byte = 8'h01;         // WCTEMP 343 K
        12'd268: ctrl_byte = 8'h66;
        12'd269: ctrl_byte = 8'h01;         // CCTEMP 358 K
        12'd512: ctrl_byte = 8'h66;         // SQES
        12'd513: ctrl_byte = 8'h44;         // CQES
        12'd111: ctrl_byte = 8'd1;          // CNTRLTYPE: I/O controller
        12'd516: ctrl_byte = 8'd2;          // NN
        12'd520: ctrl_byte = 8'h09;         // ONCS: Compare, Write Zeroes
        12'd525: ctrl_byte = 8'd1;          // VWC
        default: ctrl_byte = (a >= 12'd12 && a < 12'd24) ? 8'h20 : 8'h00;
      endcase
    end
  endfunction
  function [7:0] ns_byte(input [11:0] a);
    begin
      case (a)
        12'd1, 12'd9, 12'd17: ns_byte = 8'h08;   // NSZE, NCAP, NUSE = 2048 blocks
        12'd33: ns_byte = 8'h01;                 // DLFEAT: deallocated or unwritten blocks read as zeroes
        12'd120: ns_byte = 8'h01;                // EUI64 (0x0000c0de00000001, little endian)
        12'd124: ns_byte = 8'hde;
        12'd125: ns_byte = 8'hc0;
        12'd130: ns_byte = 8'd9;                 // LBAF0: 2^9 byte blocks
        default: ns_byte = 8'h00;
      endcase
    end
  endfunction
  // one 16-byte beat of an identify structure: sel 0 controller, 1 active namespace list, 2 namespace 1, 3 zeros, 4 namespace
  // identification descriptor list (one descriptor: EUI64)
  function [127:0] id_beat(input [2:0] sel, input [7:0] w);
    integer k;
    reg [11:0] a;
    reg [127:0] r;
    begin
      r = 128'd0;
      for (k = 0; k < 16; k = k + 1) begin
        a = {w, 4'b0} + k;
        case (sel)
          3'd0: r[8*k +: 8] = ctrl_byte(a);
          3'd1: r[8*k +: 8] = (a == 12'd0) ? 8'h01 : 8'h00;
          3'd2: r[8*k +: 8] = ns_byte(a);
          3'd4: r[8*k +: 8] = (a == 12'd0) ? 8'h01 : (a == 12'd1) ? 8'h08 : (a == 12'd4) ? 8'h01 : (a == 12'd8) ? 8'hde : (a == 12'd9) ? 8'hc0 : 8'h00;
          default: r[8*k +: 8] = 8'h00;
        endcase
      end
      id_beat = r;
    end
  endfunction

  // ---- namespace data (2048 blocks of 512 bytes = 65536 words of 16 bytes)
  reg [127:0] ram [0:65535];
  integer ri;
  initial begin
    for (ri = 0; ri < 65536; ri = ri + 1) ram[ri] = 128'd0;
  end

  // ---- engine
  localparam S_IDLE = 0, S_FETCH = 1, S_FETCH_D = 2, S_EXEC = 3, S_DWAIT = 4, S_CPL = 5, S_CPL_W = 6, S_XSETUP = 7, S_XCHUNK = 8, S_XBEAT = 9,
             S_XBEAT_D = 10, S_XNEXT = 11, S_XLIST = 12, S_XLIST_D = 13, S_ZERO = 14;
  reg [4:0]   st, after;
  reg [2:0]   cur;                // queue index being served
  reg [2:0]   rr;
  reg         x_cmp, cmp_fail;    // Compare in progress / a compared beat differed
  reg [511:0] sqe;
  reg [127:0] rd_data;
  reg [1:0]   fb;
  reg [10:0]  stat;
  reg [31:0]  dw0v;
  reg [15:0]  cur_cid, cur_sqhd;
  reg         dm_busy;
  reg [2:0]   gap;
  wire        dm_idle = !dm_busy && gap == 0;
  // data transfer state
  reg         x_dir;              // 0: controller to host (Identify, Read), 1: host to controller (Write)
  reg [2:0]   x_id;               // identify structure selector
  reg         x_ram;              // data lives in the namespace RAM
  reg [15:0]  x_base;             // RAM word index of the start of the transfer
  reg [15:0]  x_woff;             // words transferred
  reg [15:0]  x_rem;              // bytes still to move
  reg [31:0]  x_addr;             // host address of the current chunk
  reg [15:0]  x_chunk;            // bytes left in the current chunk
  reg         x_list_mode;
  reg [63:0]  x_list;
  reg [9:0]   x_list_left;
  reg [63:0]  x_ent;

  function [15:0] q_next(input [15:0] v, input [15:0] size);
    begin q_next = (v + 16'd1 >= size) ? 16'd0 : v + 16'd1; end
  endfunction

  // a submission queue has work when it holds entries and its completion queue has room (Base 3.3.1.2.1); round robin from the one after `rr`
  reg [4:0] has;
  integer h;
  always @* begin
    for (h = 0; h < 5; h = h + 1) has[h] = sq_on[h] && sq_head[h] != sq_tail[h] && !(cq_on[h] && q_next(cq_tail[h], cq_size[h]) == cq_head[h]);
  end
  reg       pick_ok;
  reg [2:0] pick_q;
  integer   pj;
  always @* begin
    pick_ok = 0; pick_q = 0;
    for (pj = 1; pj <= 5; pj = pj + 1)
      if (!pick_ok && has[(rr + pj) % 5]) begin pick_ok = 1; pick_q = (rr + pj) % 5; end
  end
  wire [31:0] sq_ent_addr = sq_base[cur][31:0] + ({16'd0, sq_head[cur]} << 6);
  wire [31:0] cq_ent_addr = cq_base[cur][31:0] + ({16'd0, cq_tail[cur]} << 4);
  wire [127:0] cqe_word = {4'd0, stat[10:8], stat[7:0], cq_phase[cur], cur_cid, 13'd0, cur, cur_sqhd, 32'd0, dw0v};

  task automatic dma_read(input [31:0] a, input [4:0] nxt);
    begin dm_req <= 1; dm_we <= 0; dm_addr <= a; dm_busy <= 1; after <= nxt; st <= S_DWAIT; end
  endtask
  task automatic dma_write(input [31:0] a, input [127:0] d, input [4:0] nxt);
    begin dm_req <= 1; dm_we <= 1; dm_addr <= a; dm_wdata <= d; dm_be <= 16'hffff; dm_busy <= 1; after <= nxt; st <= S_DWAIT; end
  endtask

  wire [7:0]  opc    = sqe[7:0];
  wire [1:0]  psdt   = sqe[15:14];
  wire [31:0] nsid   = sqe[63:32];
  wire [63:0] prp1   = sqe[255:192];
  wire [63:0] prp2   = sqe[319:256];
  wire [31:0] cdw10  = sqe[351:320];
  wire [31:0] cdw11  = sqe[383:352];
  wire [31:0] cdw12  = sqe[415:384];
  wire [64:0] slba_end = {1'b0, cdw11, cdw10} + {49'd0, cdw12[15:0]} + 65'd1;
  wire [31:0] xfer_bytes = ({16'd0, cdw12[15:0]} + 32'd1) << 9;
  // PRP geometry of the current command (4 KiB memory pages)
  wire [15:0] first_room  = 16'd4096 - {4'd0, prp1[11:0]};
  wire [15:0] first_chunk = first_room > x_rem ? x_rem : first_room;
  wire [15:0] rem_after   = x_rem - first_chunk;

  reg rb_busy;
  reg pending_irq, irq_active;
  reg [2:0] irq_gap;
  integer i;
  always @(posedge clk) begin
    if (!rstn) begin
      cc <= 0; rdy <= 0; shst <= 0; aqa <= 0; intms <= 0; asq <= 0; acq <= 0; rdy_cnt <= 0; rdy_to <= 0; shn_cnt <= 0;
      for (i = 0; i < 5; i = i + 1) begin
        sq_size[i] <= 0; sq_head[i] <= 0; sq_tail[i] <= 0; sq_base[i] <= 0; sq_on[i] <= 0;
        cq_size[i] <= 0; cq_tail[i] <= 0; cq_head[i] <= 0; cq_base[i] <= 0; cq_phase[i] <= 1; cq_on[i] <= 0; cq_ien[i] <= 0;
      end
      f_temp <= 26'h0157; f_vwc <= 1; f_nq_set <= 0;
      st <= S_IDLE; after <= S_IDLE; cur <= 0; rr <= 0; sqe <= 0; rd_data <= 0; fb <= 0; stat <= 0; dw0v <= 0; cur_cid <= 0; cur_sqhd <= 0;
      dm_busy <= 0; gap <= 0; dm_req <= 0; dm_we <= 0; dm_addr <= 0; dm_wdata <= 0; dm_be <= 0;
      x_dir <= 0; x_id <= 0; x_ram <= 0; x_base <= 0; x_woff <= 0; x_rem <= 0; x_addr <= 0; x_chunk <= 0; x_list_mode <= 0; x_list <= 0;
      x_list_left <= 0; x_ent <= 0;
      rb_ack <= 0; rb_rdata <= 0; rb_busy <= 0; pending_irq <= 0; irq_active <= 0; irq_gap <= 0; irq <= 0;
    end else begin
      rb_ack <= 0;
      // ---- CSTS.RDY and CSTS.SHST timing
      if (rdy_cnt != 0) begin
        rdy_cnt <= rdy_cnt - 1;
        if (rdy_cnt == 1) rdy <= rdy_to;
      end
      if (shn_cnt != 0) begin
        shn_cnt <= shn_cnt - 1;
        if (shn_cnt == 1) shst <= 2;
      end
      // ---- register bus
      if (rb_busy) begin
        rb_busy <= 0;
      end else if (rb_req) begin
        rb_busy <= 1; rb_ack <= 1;
        if (!rb_we) begin
          case ({ra[15:2], 2'b00})
            16'h0000: rb_rdata <= cap_lo;
            16'h0004: rb_rdata <= cap_hi;
            16'h0008: rb_rdata <= 32'h0002_0100;
            16'h000c, 16'h0010: rb_rdata <= intms;
            16'h0014: rb_rdata <= {8'd0, cc};
            16'h001c: rb_rdata <= {28'd0, shst, 1'b0, rdy};
            16'h0024: rb_rdata <= aqa;
            16'h0028: rb_rdata <= {asq[31:12], 12'd0};
            16'h002c: rb_rdata <= asq[63:32];
            16'h0030: rb_rdata <= {acq[31:12], 12'd0};
            16'h0034: rb_rdata <= acq[63:32];
            default: rb_rdata <= 32'd0;
          endcase
        end else begin
          case ({ra[15:2], 2'b00})
            16'h000c: intms <= intms | rb_wdata;
            16'h0010: intms <= intms & ~rb_wdata;
            16'h0014: begin
              cc <= rb_wdata[23:0] & 24'hff_fff1;
              if (!cc[0] && rb_wdata[0]) begin
                // enable: the Admin queues come into being from AQA, ASQ, ACQ
                shst <= 0; shn_cnt <= 0; rdy_cnt <= 8'd40; rdy_to <= 1;
                sq_on[0] <= 1; sq_base[0] <= asq; sq_size[0] <= {4'd0, aqa[11:0]} + 16'd1; sq_head[0] <= 0; sq_tail[0] <= 0;
                cq_on[0] <= 1; cq_base[0] <= acq; cq_size[0] <= {4'd0, aqa[27:16]} + 16'd1; cq_tail[0] <= 0; cq_head[0] <= 0; cq_phase[0] <= 1; cq_ien[0] <= 1;
              end else if (cc[0] && !rb_wdata[0]) begin
                // Controller Reset: queues deleted, features back to defaults; RDY falls once ready to be re-enabled
                rdy_cnt <= 8'd40; rdy_to <= 0; st <= S_IDLE; pending_irq <= 0;
                for (i = 0; i < 5; i = i + 1) begin sq_on[i] <= 0; cq_on[i] <= 0; sq_head[i] <= 0; sq_tail[i] <= 0; cq_tail[i] <= 0; cq_head[i] <= 0; cq_phase[i] <= 1; end
                f_temp <= 26'h0157; f_vwc <= 1; f_nq_set <= 0;
              end
              if (rb_wdata[15:14] != 0 && rb_wdata[0] && cc[15:14] == 0 && shst == 0) begin shst <= 1; shn_cnt <= 8'd30; end
            end
            16'h0024: aqa <= rb_wdata & 32'h0fff_0fff;
            16'h0028: asq[31:0] <= {rb_wdata[31:12], 12'd0};
            16'h002c: asq[63:32] <= rb_wdata;
            16'h0030: acq[31:0] <= {rb_wdata[31:12], 12'd0};
            16'h0034: acq[63:32] <= rb_wdata;
            default: begin
              // doorbells at 1000h + n * 8: SQ0 tail 1000h, CQ0 head 1008h, SQ1 tail 1010h, CQ1 head 1018h
              // doorbells at 1000h + 16 * qid (submission queue tail) and 1008h + 16 * qid (completion queue head), qid 0 .. 4
              if (ra >= 16'h1000 && ra < 16'h1050 && ra[2:0] == 3'd0) begin
                if (!ra[3]) begin
                  if (sq_on[(ra - 16'h1000) >> 4] && rb_wdata[15:0] < sq_size[(ra - 16'h1000) >> 4]) sq_tail[(ra - 16'h1000) >> 4] <= rb_wdata[15:0];
                end else begin
                  if (cq_on[(ra - 16'h1000) >> 4] && rb_wdata[15:0] < cq_size[(ra - 16'h1000) >> 4]) cq_head[(ra - 16'h1000) >> 4] <= rb_wdata[15:0];
                end
              end
            end
          endcase
        end
      end
      // ---- the DMA bus: one request at a time; ack ends it, then a gap cycle
      if (dm_busy && dm_ack) begin dm_req <= 0; dm_busy <= 0; gap <= 1; end
      else if (gap != 0) gap <= gap - 1;
      // ---- engine
      case (st)
        S_IDLE: if (running && dm_idle) begin
          if (pick_ok) begin cur <= pick_q; rr <= pick_q; fb <= 0; st <= S_FETCH; end
        end
        S_FETCH: if (dm_idle) dma_read(sq_ent_addr + {26'd0, fb, 4'd0}, S_FETCH_D);
        S_FETCH_D: begin
          sqe[128*fb +: 128] <= rd_data;
          if (fb == 3) begin
            cur_sqhd <= q_next(sq_head[cur], sq_size[cur]);
            sq_head[cur] <= q_next(sq_head[cur], sq_size[cur]);
            st <= S_EXEC;
          end else begin fb <= fb + 1; st <= S_FETCH; end
        end
        S_DWAIT: if (dm_busy && dm_ack) begin rd_data <= dm_rdata; st <= after; end
        S_EXEC: begin
          cur_cid <= sqe[31:16];
          stat = ST_OK; dw0v = 32'd0; x_dir <= 0; x_ram <= 0; x_id <= 0; x_woff <= 0; x_list_mode <= 0; x_cmp <= 0; cmp_fail <= 0;
          st <= S_CPL;
          if (cur == 0) begin
            case (opc)
              8'h06: begin  // Identify
                x_rem <= 16'd4096;
                case (cdw10[7:0])
                  8'h01: begin x_id <= 0; st <= S_XSETUP; end
                  8'h02: begin
                    if (nsid >= 32'hffff_fffe) stat = ST_INV_FIELD; else begin x_id <= (nsid == 0) ? 3'd1 : 3'd3; st <= S_XSETUP; end
                  end
                  8'h07: begin
                    if (cdw11[31:24] != 8'd0) stat = ST_INV_FIELD;
                    else if (nsid >= 32'hffff_fffe) stat = ST_INV_FIELD; else begin x_id <= (nsid == 0) ? 3'd1 : 3'd3; st <= S_XSETUP; end
                  end
                  8'h00: begin
                    if (nsid == 0 || (nsid > 2 && nsid != 32'hffff_ffff)) stat = ST_INV_NS;
                    else begin x_id <= (nsid == 1) ? 3'd2 : 3'd3; st <= S_XSETUP; end
                  end
                  8'h03: begin  // Namespace Identification Descriptor list
                    if (nsid != 1) stat = ST_INV_NS; else begin x_id <= 3'd4; st <= S_XSETUP; end
                  end
                  8'h05: begin  // I/O Command Set specific Identify Namespace (NVM): zeros
                    if (nsid == 0 || nsid > 2) stat = ST_INV_NS; else begin x_id <= 3'd3; st <= S_XSETUP; end
                  end
                  8'h06: begin  // I/O Command Set specific Identify Controller (NVM): zeros
                    if (cdw11[31:24] != 8'd0) stat = ST_INV_FIELD; else begin x_id <= 3'd3; st <= S_XSETUP; end
                  end
                  8'h08: begin  // I/O Command Set Independent Identify Namespace: all fields zero
                    if (nsid == 0 || (nsid > 2 && nsid != 32'hffff_ffff)) stat = ST_INV_NS; else begin x_id <= 3'd3; st <= S_XSETUP; end
                  end
                  default: stat = ST_INV_FIELD;
                endcase
              end
              8'h05: begin  // Create I/O Completion Queue
                if (cdw10[15:0] == 0 || cdw10[15:0] > 4 || cq_on[cdw10[2:0]]) stat = ST_INV_QID;
                else if (cdw10[31:16] == 0 || cdw10[31:16] > 63 || cc[23:20] != 4'd4) stat = ST_INV_QSIZE;
                else if (cdw11[31:16] >= 1) stat = ST_INV_IV;
                else if (!cdw11[0]) stat = ST_INV_FIELD;
                else if (prp1[11:0] != 0) stat = ST_PRP_OFF;
                else begin cq_on[cdw10[2:0]] <= 1; cq_base[cdw10[2:0]] <= prp1; cq_size[cdw10[2:0]] <= cdw10[31:16] + 16'd1; cq_tail[cdw10[2:0]] <= 0; cq_head[cdw10[2:0]] <= 0; cq_phase[cdw10[2:0]] <= 1; cq_ien[cdw10[2:0]] <= cdw11[1]; end
              end
              8'h01: begin  // Create I/O Submission Queue (its completion queue is the one with the same identifier)
                if (cdw10[15:0] == 0 || cdw10[15:0] > 4 || sq_on[cdw10[2:0]]) stat = ST_INV_QID;
                else if (cdw11[31:16] == 0 || cdw11[31:16] > 4 || cdw11[31:16] != cdw10[15:0]) stat = ST_INV_QID;
                else if (!cq_on[cdw10[2:0]]) stat = ST_CQ_INVALID;
                else if (cdw10[31:16] == 0 || cdw10[31:16] > 63 || cc[19:16] != 4'd6) stat = ST_INV_QSIZE;
                else if (!cdw11[0]) stat = ST_INV_FIELD;
                else if (prp1[11:0] != 0) stat = ST_PRP_OFF;
                else begin sq_on[cdw10[2:0]] <= 1; sq_base[cdw10[2:0]] <= prp1; sq_size[cdw10[2:0]] <= cdw10[31:16] + 16'd1; sq_head[cdw10[2:0]] <= 0; sq_tail[cdw10[2:0]] <= 0; end
              end
              8'h04: begin  // Delete I/O Completion Queue
                if (cdw10[15:0] == 0 || cdw10[15:0] > 4 || !cq_on[cdw10[2:0]]) stat = ST_INV_QID;
                else if (sq_on[cdw10[2:0]]) stat = ST_INV_QDEL;
                else cq_on[cdw10[2:0]] <= 0;
              end
              8'h00: begin  // Delete I/O Submission Queue
                if (cdw10[15:0] == 0 || cdw10[15:0] > 4 || !sq_on[cdw10[2:0]]) stat = ST_INV_QID;
                else sq_on[cdw10[2:0]] <= 0;
              end
              8'h09: begin  // Set Features
                case (cdw10[7:0])
                  8'h04, 8'h06, 8'h07: begin
                    if (cdw10[31]) stat = ST_NOT_SAVEABLE;
                    else if (cdw10[7:0] == 8'h04) f_temp <= cdw11[25:0];
                    else if (cdw10[7:0] == 8'h06) f_vwc <= cdw11[0];
                    else begin
                      if (cdw11[15:0] == 16'hffff || cdw11[31:16] == 16'hffff) stat = ST_INV_FIELD;
                      else if (sq_on[1] || cq_on[1] || sq_on[2] || cq_on[2] || sq_on[3] || cq_on[3] || sq_on[4] || cq_on[4]) stat = ST_SEQ_ERR;
                      else begin f_nq_set <= 1; dw0v = 32'h0003_0003; end   // four I/O queue pairs whatever is requested (NSQA = NCQA = 3)
                    end
                  end
                  default: stat = ST_INV_FIELD;
                endcase
              end
              8'h0a: begin  // Get Features
                if (cdw10[7:0] != 8'h04 && cdw10[7:0] != 8'h06 && cdw10[7:0] != 8'h07) stat = ST_INV_FIELD;
                else case (cdw10[10:8])
                  3'd0: dw0v = (cdw10[7:0] == 8'h04) ? {6'd0, f_temp} : (cdw10[7:0] == 8'h06) ? {31'd0, f_vwc} : 32'h0003_0003;
                  3'd1: dw0v = (cdw10[7:0] == 8'h04) ? 32'h0157 : (cdw10[7:0] == 8'h06) ? 32'd1 : 32'h0003_0003;
                  3'd3: dw0v = (cdw10[7:0] == 8'h07) ? 32'd0 : 32'd4;
                  default: stat = ST_INV_FIELD;
                endcase
              end
              8'h08: begin  // Abort: no command stays outstanding long enough to be aborted
                if (cdw10[15:0] > 4 || (cdw10[15:0] != 0 && !sq_on[cdw10[2:0]])) stat = ST_INV_QID;
                else dw0v = 32'd1;
              end
              default: stat = ST_INV_OPC;
            endcase
          end else begin
            case (opc)
              8'h00: if (nsid != 1 && nsid != 32'hffff_ffff) stat = ST_INV_NS;   // Flush
              8'h01, 8'h02: begin                                                // Write, Read
                if (nsid != 1) stat = ST_INV_NS;
                else if (xfer_bytes > 32768) stat = ST_INV_FIELD;
                else if (slba_end > 65'd2048) stat = ST_LBA_RANGE;
                else if (psdt != 0) stat = ST_INV_FIELD;
                else begin
                  x_dir <= (opc == 8'h01); x_ram <= 1; x_base <= {cdw10[10:0], 5'd0}; x_rem <= xfer_bytes[15:0]; st <= S_XSETUP;
                end
              end
              8'h05: begin                                                       // Compare
                if (nsid != 1) stat = ST_INV_NS;
                else if (xfer_bytes > 32768) stat = ST_INV_FIELD;
                else if (slba_end > 65'd2048) stat = ST_LBA_RANGE;
                else if (psdt != 0) stat = ST_INV_FIELD;
                else begin
                  x_dir <= 1; x_cmp <= 1; x_ram <= 1; x_base <= {cdw10[10:0], 5'd0}; x_rem <= xfer_bytes[15:0]; st <= S_XSETUP;
                end
              end
              8'h08: begin                                                       // Write Zeroes
                if (nsid != 1) stat = ST_INV_NS;
                else if (slba_end > 65'd2048) stat = ST_LBA_RANGE;
                else begin x_base <= {cdw10[10:0], 5'd0}; x_rem <= xfer_bytes[15:0]; x_woff <= 0; st <= S_ZERO; end
              end
              default: stat = ST_INV_OPC;
            endcase
          end
        end
        // Write Zeroes: clear the 16-byte words of the blocks
        S_ZERO: begin
          if (x_rem == 0) st <= S_CPL;
          else begin ram[x_base + x_woff] <= 128'd0; x_woff <= x_woff + 1; x_rem <= x_rem - 16'd16; end
        end
        // ---- data transfer: PRP entry 1, then PRP entry 2 as a data page or a PRP list (Base 2.1 4.3.1)
        S_XSETUP: begin
          x_woff <= 0;
          x_addr <= {prp1[31:2], 2'b00};
          x_chunk <= first_chunk;
          if (prp1[1:0] != 0) begin stat = ST_PRP_OFF; st <= S_CPL; end
          else if (rem_after != 0 && rem_after <= 16'd4096 && prp2[11:0] != 0) begin stat = ST_PRP_OFF; st <= S_CPL; end
          else if (rem_after > 16'd4096 && prp2[2:0] != 0) begin stat = ST_PRP_OFF; st <= S_CPL; end
          else st <= S_XCHUNK;
        end
        S_XCHUNK: begin
          if (x_chunk == 0) st <= S_XNEXT; else st <= S_XBEAT;
        end
        S_XBEAT: if (dm_idle) begin
          if (x_dir == 0) dma_write(x_addr, x_ram ? ram[x_base + x_woff] : id_beat(x_id, x_woff[7:0]), S_XBEAT_D);
          else dma_read(x_addr, S_XBEAT_D);
        end
        S_XBEAT_D: begin
          if (x_dir == 1 && !x_cmp) ram[x_base + x_woff] <= rd_data;
          if (x_cmp && rd_data != ram[x_base + x_woff]) cmp_fail <= 1;
          x_woff <= x_woff + 1; x_addr <= x_addr + 32'd16; x_chunk <= x_chunk - 16'd16; x_rem <= x_rem - 16'd16;
          st <= S_XCHUNK;
        end
        S_XNEXT: begin
          // the current chunk (a page) is done: is there another?
          if (x_rem == 0) begin if (cmp_fail) stat = ST_CMP_FAIL; st <= S_CPL; end
          else if (!x_list_mode && x_rem <= 16'd4096) begin
            // PRP entry 2 is the last data page
            x_addr <= {prp2[31:12], 12'd0}; x_chunk <= x_rem; st <= S_XCHUNK;
          end else begin
            if (!x_list_mode) begin x_list <= prp2; x_list_mode <= 1; x_list_left <= 10'd512 - {1'b0, prp2[11:3]}; end
            st <= S_XLIST;
          end
        end
        S_XLIST: if (dm_idle) dma_read({x_list[31:4], 4'd0}, S_XLIST_D);
        S_XLIST_D: begin
          x_ent = x_list[3] ? rd_data[127:64] : rd_data[63:0];
          if (x_ent[11:0] != 0) begin stat = ST_PRP_OFF; st <= S_CPL; end
          else if (x_list_left == 1 && x_rem > 16'd4096) begin
            // the last entry of a list page points at the next list page
            x_list <= x_ent; x_list_left <= 10'd512; st <= S_XLIST;
          end else begin
            x_addr <= x_ent[31:0]; x_chunk <= x_rem > 16'd4096 ? 16'd4096 : x_rem;
            x_list <= x_list + 64'd8; x_list_left <= x_list_left - 10'd1; st <= S_XCHUNK;
          end
        end
        // ---- completion queue entry (Base 2.1 Figure 96: dword 0 result, dword 2 SQHD / SQID, dword 3 CID / phase / status)
        S_CPL: begin
          if (!cq_on[cur]) st <= S_IDLE;       // the queue went away (Controller Reset): nothing to post
          else if (q_next(cq_tail[cur], cq_size[cur]) != cq_head[cur] && dm_idle) dma_write(cq_ent_addr, cqe_word, S_CPL_W);
        end
        S_CPL_W: begin
          cq_tail[cur] <= q_next(cq_tail[cur], cq_size[cur]);
          if (cq_tail[cur] + 16'd1 >= cq_size[cur]) cq_phase[cur] <= ~cq_phase[cur];
          if (cq_ien[cur] && !intms[0]) pending_irq <= 1;
          st <= S_IDLE;
        end
        default: st <= S_IDLE;
      endcase
      // ---- MSI request: level until the shell's ack, then a gap
      if (irq_active && irq_ack) begin irq_active <= 0; irq_gap <= 3; end
      else if (irq_gap != 0) irq_gap <= irq_gap - 1;
      else if (!irq_active && pending_irq) begin irq_active <= 1; pending_irq <= 0; end
      irq <= irq_active;
    end
  end
endmodule
