// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Independent SystemVerilog reference of a small OpenCAPI device AFU: the transaction layer TLX of the device with a 64 KiB memory and a configuration space. Written from
// the OpenCAPI 3.0 / 3.1 / 4.0 Transaction Layer Specifications (control flit templates, section 6; credits, section 3; the packet figures of section 2) and the rule
// catalogue docs/ref/opencapi/rules.md; not derived from crates/opencapi.
//
// It executes the host commands rd_mem, write_mem, pr_rd_mem, pr_wr_mem, config_read and config_write (opcodes x'20', x'81', x'28', x'86', x'E0', x'E1'), answers with
// mem_rd_response (x'01') and mem_wr_response (x'04') (reads of 128 / 256 bytes are split into 64-byte parts in reverse dPart order when the tag is odd), grants VC 1 /
// DCP 1 credits to the host with return_tl_credits (x'08') and keeps the VC 0 / DCP 0 credits the host returns with return_tlx_credits (x'01').
// Template slot layout (28-bit slots, 16 per 448-bit content): x'00' credit location at slot 0 and a 6-slot location at slot 4, x'01' four 4-slot locations, x'02' eight
// 2-slot locations, x'03' locations of 4, 6 and 6 slots at 0, 4 and 10.
// Fault knobs (svf, one shot, armed svaf clocks after the first frame): 12 TlOpcode (OC-TL-1), 13 TlTemplate (OC-TL-3), 14 TlReserved (OC-TL-4), 15 TlTagMatch (OC-TL-11),
// 16 TlCreditPool (OC-TL-9), 17 TlDlength (OC-TL-13), 40 TlSlots (OC-TL-2), 41 TlCreditSlot (OC-TL-5), 42 TlVcCredit (OC-TL-6), 43 TlCreditMax (OC-TL-8), 44 TlDataRun (OC-TL-10).
`timescale 1ps/1ps

module oc_afu #(parameter integer REV = 0) (     // 0: TL 3.0, 1: TL 3.1, 2: TL 4.0
  input  wire         clk,
  input  wire         f_valid,
  input  wire [5:0]   f_tmpl,
  input  wire [447:0] f_ctl,
  input  wire [3:0]   f_nd,
  input  wire [4095:0] f_data,
  output reg          t_valid,
  output reg  [5:0]   t_tmpl,
  output reg  [447:0] t_ctl,
  output reg  [3:0]   t_nd,
  output reg  [4095:0] t_data,
  input  wire         t_take,
  input  wire [7:0]   svf,
  input  wire [31:0]  svaf,
  output reg  [31:0]  n_exec
);
  reg [511:0] mem [0:1023];
  reg [511:0] cfgm [0:15];
  // response queue
  reg [15:0]  q_tag [0:63];
  reg [7:0]   q_op  [0:63];
  reg [1:0]   q_dl  [0:63];
  reg [1:0]   q_dp  [0:63];
  reg [2:0]   q_nd  [0:63];
  reg         q_cr  [0:63];           // the VC 1 credit of the command goes back to the host with this response
  reg [2047:0] q_dat [0:63];
  integer     q_h, q_t;
  integer     tlx_vc0, tlx_dcp0, ret_vc1, ret_dcp1, cyc, started;
  reg         fired, hold;
  integer     i, p, s, dptr, parts, ix, j, nd_p, vcn, dcn;
  reg [447:0] ctl_sh;
  reg [111:0] pk;
  reg [7:0]   opc;
  reg [15:0]  tag;
  reg [1:0]   dl;
  reg [63:0]  pa;
  reg [2:0]   pl;
  reg [511:0] blk;
  reg [447:0] cv;
  reg [2047:0] rd;
  integer     off, len, base;

  initial begin
    for (i = 0; i < 1024; i = i + 1) mem[i] = 512'b0;
    for (i = 0; i < 16; i = i + 1) cfgm[i] = 512'b0;
    q_h = 0; q_t = 0; tlx_vc0 = 0; tlx_dcp0 = 0; ret_vc1 = 12; ret_dcp1 = 40; cyc = 0; started = 0; fired = 0; hold = 0;
    t_valid = 0; t_tmpl = 0; t_ctl = 0; t_nd = 0; t_data = 0; n_exec = 0;
  end

  function automatic integer slot_start(input [5:0] tm, input integer n);   // start slot of the n-th packet location of a template, -1 if none
    begin
      slot_start = -1;
      case (tm)
        6'd0: if (n == 0) slot_start = 0; else if (n == 1) slot_start = 4;
        6'd1: if (n < 4) slot_start = 4 * n;
        6'd2: if (n < 8) slot_start = 2 * n;
        6'd3: if (n == 0) slot_start = 0; else if (n == 1) slot_start = 4; else if (n == 2) slot_start = 10;
        default: ;
      endcase
    end
  endfunction

  function automatic integer dflits(input [7:0] o, input [1:0] d);          // 64-byte data flits that go with a host command (5.1.3)
    begin
      dflits = 0;
      if (o == 8'h81) dflits = (d == 2'd1) ? 1 : (d == 2'd2) ? 2 : (d == 2'd3) ? 4 : 0;
      else if (o == 8'h86 || o == 8'hE1) dflits = 1;
    end
  endfunction

  task automatic enq(input cr, input [7:0] o, input [15:0] tg, input [1:0] d, input [1:0] dp_, input [2:0] n, input [2047:0] dat);
    begin
      q_op[q_t % 64] = o; q_tag[q_t % 64] = tg; q_dl[q_t % 64] = d; q_dp[q_t % 64] = dp_; q_nd[q_t % 64] = n; q_cr[q_t % 64] = cr; q_dat[q_t % 64] = dat; q_t = q_t + 1;
    end
  endtask

  always @(posedge clk) begin
    if (t_take) t_valid <= 1'b0;
    if (started) cyc = cyc + 1;
    // ---------------------------------------------------------------- frames from the DLX
    if (f_valid) begin
      started = 1;
      dptr = 0;
      for (p = 0; p < 8; p = p + 1) begin
        s = slot_start(f_tmpl, p);
        if (s >= 0) begin
          ctl_sh = f_ctl >> (28 * s);
          pk = ctl_sh[111:0];
          opc = pk[7:0];
          tag = pk[107:92];
          dl = pk[111:110];
          pl = pk[111:109];
          case (opc)
            8'h01: begin                                       // return_tlx_credits: TLX VC 0 and DCP 0 (bits 11:8, 37:32)
              tlx_vc0 = tlx_vc0 + pk[11:8];
              tlx_dcp0 = tlx_dcp0 + pk[37:32];
            end
            8'h20, 8'h81, 8'h28, 8'h86, 8'hE0, 8'hE1: begin
              if (opc == 8'h20 || opc == 8'h81) begin
                if (opc == 8'h20 && REV >= 1) pa = {pk[91:84], pk[83:56], pk[55:33], 5'b0};   // rd_mem of TL 3.1 / 4.0 has a 32-byte address granule (MAD)
                else pa = {pk[91:84], pk[83:56], pk[55:34], 6'b0};
              end else pa = {pk[91:84], pk[83:56], pk[55:28]};
              nd_p = dflits(opc, dl);
              ret_dcp1 = ret_dcp1 + nd_p;
              n_exec = n_exec + 1;
              case (opc)
                8'h20: begin
                  parts = (dl == 2'd1) ? 1 : (dl == 2'd2) ? 2 : 4;
                  base = ((pa >> 6) & 1023) & ~(parts - 1);
                  rd = 2048'b0;
                  for (j = 0; j < parts; j = j + 1) rd[512*j +: 512] = mem[(base + j) & 1023];
                  if (parts > 1 && tag[0]) begin
                    for (j = parts - 1; j >= 0; j = j - 1) enq(j == 0, 8'h01, tag, 2'd1, j[1:0], 3'd1, {1536'b0, rd[512*j +: 512]});
                  end else if (parts == 2 && svf == 8'd17 && !fired && cyc > svaf) begin
                    fired = 1;
                    enq(1'b0, 8'h01, tag, 2'd1, 2'd0, 3'd1, {1536'b0, rd[511:0]});
                    enq(1'b1, 8'h01, tag, 2'd1, 2'd0, 3'd1, {1536'b0, rd[511:0]});
                  end else enq(1'b1, 8'h01, tag, dl, 2'd0, parts[2:0], rd);
                end
                8'h81: begin
                  parts = nd_p;
                  base = ((pa >> 6) & 1023) & ~(parts - 1);
                  for (j = 0; j < parts; j = j + 1) mem[(base + j) & 1023] = f_data[512*(dptr + j) +: 512];
                  enq(1'b1, 8'h04, tag, dl, 2'd0, 3'd0, 2048'b0);
                end
                8'h28: enq(1'b1, 8'h01, tag, 2'd1, 2'd0, 3'd1, {1536'b0, mem[(pa >> 6) & 1023]});
                8'hE0: enq(1'b1, 8'h01, tag, 2'd1, 2'd0, 3'd1, {1536'b0, cfgm[(pa >> 6) & 15]});
                8'h86, 8'hE1: begin
                  off = pa[5:0];
                  len = 1 << ((pl > 5) ? 5 : pl);
                  blk = (opc == 8'h86) ? mem[(pa >> 6) & 1023] : cfgm[(pa >> 6) & 15];
                  for (j = 0; j < len; j = j + 1) blk[8*(off + j) +: 8] = f_data[512*dptr + 8*(off + j) +: 8];
                  if (opc == 8'h86) mem[(pa >> 6) & 1023] = blk; else cfgm[(pa >> 6) & 15] = blk;
                  enq(1'b1, 8'h04, tag, 2'd1, 2'd0, 3'd0, 2048'b0);
                end
                default: ;
              endcase
              dptr = dptr + nd_p;
            end
            default: ;
          endcase
        end
      end
    end
    // ---------------------------------------------------------------- frame to the DLX
    if (hold) hold = 0;                                        // the cycle after a take: the DLX has not seen t_valid low yet
    else if (t_take) hold = 1;
    if (!t_valid && !t_take && !hold) begin
      if (started && ((svf >= 8'd12 && svf <= 8'd14) || svf == 8'd16 || (svf >= 8'd40 && svf <= 8'd42)) && !fired && cyc > svaf) begin
        fired = 1;
        t_ctl <= 448'b0; t_nd <= 0; t_data <= 0; t_tmpl <= 6'd0;
        case (svf)
          8'd12: begin t_tmpl <= 6'd1; t_ctl <= 448'hFE; end                 // an opcode no TLX operation has
          8'd13: t_tmpl <= 6'd15;                                            // a template no revision defines
          8'd14: t_ctl <= 448'd1 << 56;                                      // a reserved slot (slot 2 of template x'00') is not zero
          8'd16: t_ctl <= (448'd1 << 44) | 448'h08;                          // a credit return with a bit of a pool the host direction does not have
          8'd40: begin t_tmpl <= 6'd2; t_ctl <= 448'h28; end                 // knob 40 TlSlots: dma_w.be (6 slots) in a 2-slot location
          8'd41: begin t_tmpl <= 6'd2; t_ctl <= 448'h08 << 56; end           // knob 41 TlCreditSlot: a credit return in slot 2
          8'd42: begin t_tmpl <= 6'd2; t_ctl <= 448'h50; end                 // knob 42 TlVcCredit: assign_actag (VC 3) without a VC 3 credit
          default: ;
        endcase
        t_valid <= 1'b1;
      end else if (ret_vc1 > 0 || ret_dcp1 > 0 || (svf == 8'd43 && cyc > svaf)) begin
        if (svf == 8'd43 && cyc > svaf) ret_dcp1 = ret_dcp1 + 63;       // knob 43 TlCreditMax: data credits keep coming beyond the 16-bit counter
        vcn = (ret_vc1 > 15) ? 15 : ret_vc1;
        dcn = (ret_dcp1 > 63) ? 63 : ret_dcp1;
        cv = 448'h08;                                                  // return_tl_credits: bits 7:0 opcode, 15:12 VC 1, 43:38 DCP 1 (VC 0 / DCP 0 stay 0)
        cv[15:12] = vcn[3:0]; cv[43:38] = dcn[5:0];
        t_ctl <= cv;
        t_tmpl <= 6'd0; t_nd <= 0; t_data <= 0;
        ret_vc1 = ret_vc1 - vcn; ret_dcp1 = ret_dcp1 - dcn;
        t_valid <= 1'b1;
      end else if (q_h != q_t && tlx_vc0 >= 1 && tlx_dcp0 >= q_nd[q_h % 64]) begin
        ix = q_h % 64;
        tag = q_tag[ix];
        if (svf == 8'd15 && !fired && cyc > svaf) begin tag = tag ^ 16'h8000; fired = 1; end   // knob 15 TlTagMatch: the response names a tag no command has
        t_ctl <= {420'b0, q_dl[ix], q_dp[ix], tag, q_op[ix]};      // response packet in slot 0 of a template x'02' location: bits 7:0 opcode, 23:8 CAPPTag, 25:24 dPart, 27:26 dLength
        t_tmpl <= 6'd2; t_nd <= q_nd[ix];
        if (svf == 8'd44 && !fired && cyc > svaf && q_nd[ix] == 0) begin t_nd <= 4'd1; fired = 1; end   // knob 44 TlDataRun: a data flit no packet announced
        t_data <= {2048'b0, q_dat[ix]};
        tlx_vc0 = tlx_vc0 - 1; tlx_dcp0 = tlx_dcp0 - q_nd[ix];
        if (q_cr[ix]) ret_vc1 = ret_vc1 + 1;
        q_h = q_h + 1;
        t_valid <= 1'b1;
      end
    end
  end
endmodule
