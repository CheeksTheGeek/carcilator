// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL switch decode reference: the Type 1 headers, ACS / AER capabilities, CXL DVSEC for Ports and routing decisions of a single-level switch (one Upstream Switch Port = index 0,
// NDSP Downstream Switch Ports = indices 1..NDSP with Port Number PORTNO0 + index - 1) and of the Multi-Function Device of the Upstream Port, written from PCIe Base 6.0 7.5.1.3
// (Type 1 header, 7.5.1.3.13 Bridge Control), 7.5.1.1.3 (Command), 7.3.3 (configuration routing), 2.2.4.1 (address routing), 6.12 / 7.7.11 (ACS), 7.8.4 / 6.2.4 (AER), 7.9.28 (Null
// Extended Capability) and CXL 4.0 8.1.5 (DVSEC for Ports: Alternate ranges) independently of crates/cxl (swcfg.rs / swref.rs / swacs.rs / mfd.rs): its own register file built
// from the RAW configuration writes, its own decode. Where the specification leaves a choice open the decision recorded in the Rust module docs is followed ("Defined here"). The
// Rust foreign module (crates/cxl-carc swtop.rs) sends one query per clock and takes the reply two clocks later (protocol v2):
//
//   q_kind 1  configuration request   q_addr {off[11:0] @ 43:32, function[2:0] @ 15:13, wr @ 17, type1 @ 16, dev[4:0] @ 12:8, bus[7:0] @ 7:0}, q_val = write data
//          2  memory request          q_addr = address, q_aux[0] = 64-bit header format
//          3  I/O request             q_addr[31:0] = address
//          4  Upstream Request at a Downstream Port: q_port = ingress Downstream Port (0-based), q_addr = address, q_val {len[9:0] @ 29:20 (Message: Message Code @ 27:20), First DW
//             BE @ 19:16, Requester ID @ 15:0}, q_aux {Tag @ 14:7, I/O write @ 6, 64-bit format @ 5, Message @ 4, Posted @ 3, I/O @ 2, AT @ 1:0}
//          5  Upstream Completion     q_port, q_val[15:0] = Requester ID of the destination, q_aux[0] = Relaxed Ordering
//          6  Multi-Function Device Request: q_port = sending Function, q_addr = address, q_aux {Posted @ 3, AT @ 1:0}
//          7  Multi-Function Device Completion: q_port = sending Function, q_val[7:0] = destination Function, q_aux[0] = Relaxed Ordering
//   r_val[31:0] = class | port << 8 | status << 16 | type0 << 24: class 0 reject (Unsupported Request), 1 Upstream Port (port = Function Number), 2 forward / peer on port (or
//                 Function), 3 Upstream, 4 ACS Violation, 5 header of Downstream Port, 6 BAR 0 of Downstream Port `port` (its own function), 254 undefined by the specification
//                 (no verdict), 255 not judged; status = Completion status sent or FF.  r_val[63:32] = register data of a header read.
//
// +FAULT=n (input `fault`) makes the decode break one rule (the Rust checker must catch exactly that rule):
//    99  forward a memory request nobody claims on port 0                                 CXL-SW6        100  forward a non-prefetchable hit on the next port    CXL-SW5
//   101  forward a prefetchable hit on the next port                                      CXL-SW7        102  Address[19:0] of the pf limit decode as 00000h        CXL-SW7
//   103  prefetchable decode ignores Address[63:32]                                       CXL-SW6        104  I/O hit on the next port                              CXL-SW8
//   105  Address[11:0] of the I/O limit decode as 000h                                    CXL-SW8        106  an I/O request nobody claims goes to port 0           CXL-SW9
//   107  16-bit I/O bridge ignores Address[31:16]                                         CXL-SW9        108  I/O Space Enable ignored                              CXL-SW9
//   109  Prefetchable Base / Limit read nibble 0                                          CXL-SW10       110  I/O upper 16 bits writable on a 16-bit bridge          CXL-SW10
//   111  Bus Master Enable ignored                                                        CXL-SW11       112  peer request sent Upstream without an ACS control     CXL-SW12
//   120  Source Validation off                                                            CXL-AC1        121  Source Validation: Subordinate exclusive              CXL-AC1
//   122  Translation Blocking off                                                         CXL-AC2        123  Request Redirect off (Egress Control off)            CXL-AC3
//   124  Completion Redirect off                                                          CXL-AC4        125  Completion Redirect also redirects RO Completions    CXL-AC4
//   126  Upstream Forwarding off                                                          CXL-AC5        127  Egress Control off                                   CXL-AC6
//   128  Egress Control Vector bit inverted                                               CXL-AC6        129  Direct Translated P2P off                            CXL-AC7
//   130  ACS control bits writable without capability                                     CXL-AC8        131  own Egress Control Vector bit writable               CXL-AC8
//   132  violated Non-Posted request gets no Completion                                   CXL-AC9        133  violated request completed with UR status           CXL-AC9
//   134  Signaled Target Abort not set                                                    CXL-AC9
//   140  Alternate windows decoded while Alt Memory and ID Space Enable = 0               CXL-SW13       141  Alternate windows need Memory Space Enable          CXL-SW13
//   142  Alternate window hit forwarded on the next port                                  CXL-SW13       143  Address[19:0] of the Alternate limits decode as 00000h CXL-SW13
//   144  Alternate Bus range decoded while Alt Memory and ID Space Enable = 0             CXL-SW14       145  Alternate Bus Limit exclusive                        CXL-SW14
//   146  Alternate Bus forwarding converts to Type 0                                      CXL-SW14       147  Alt BME does not override Bus Master Enable           CXL-SW15
//   148  Alt BME replaces Bus Master Enable for every requester                           CXL-SW15       149  Port Control Extensions bits 2 and 3 stuck at 0       CXL-SW16
//   150  low nibble of the Alternate Memory Base writable                                 CXL-SW16       151  ISA Enable does nothing                              CXL-SW17
//   152  ISA Enable blocks the first 256 bytes of each 1 KB                               CXL-SW17       153  ISA Enable does not forward ISA addresses Upstream   CXL-SW17
//   154  VGA Enable does nothing                                                          CXL-SW18       155  VGA forwarding ignores I/O / Memory Space Enable     CXL-SW18
//   156  VGA 16-bit Decode ignored (10-bit decode)                                         CXL-SW18       157  Bridge Control VGA 16-bit Decode bit stuck at 0       CXL-SW10
//   158  a request in the BAR of a Downstream Port is forwarded behind it                 CXL-SW5        160  I/O Request Blocking does nothing                     CXL-AC10
//   161  DSP Memory Target Access does nothing                                            CXL-AC11       162  DSP Memory Target Access: blocked request redirected  CXL-AC11
//   163  USP Memory Target Access does nothing                                            CXL-AC12       164  Unclaimed Request Redirect clear: forwarded Upstream  CXL-AC13
//   165  Unclaimed Request Redirect set: answered UR                                      CXL-AC13       166  Source Validation does not cover Upstream Messages    CXL-AC14
//   167  ACS Violation does not set its Uncorrectable Error Status bit                     CXL-AC19       168  Non-Posted violation does not set Advisory Non-Fatal  CXL-AC19
//   169  Advisory Non-Fatal Error Mask does not stop the processing                        CXL-AC19       170  header logged although the ACS Violation is masked   CXL-AC20
//   171  a later violation overwrites the Header Log while the pointer is valid           CXL-AC20       172  Header Log DW1 has a wrong Requester ID               CXL-AC20
//   173  writing 1 to the ACS Violation Status does not clear it                          CXL-AC21       174  ACS Violation Mask cannot be written                   CXL-AC21
//   175  MFD Request Redirect off                                                         CXL-AC15       176  MFD Egress Control off                               CXL-AC15
//   177  MFD Direct Translated P2P off                                                    CXL-AC15       178  MFD request nobody claims delivered to Function 0     CXL-AC15
//   179  MFD Completion Redirect off                                                       CXL-AC16       180  MFD Completion Redirect also redirects RO Completions CXL-AC16
//   181  MFD Source Validation control implemented                                        CXL-AC17       182  MFD own Egress Control Vector bit writable             CXL-AC17
//   183  MFD violated Non-Posted request gets no Completion                                CXL-AC9        184  MFD Signaled Target Abort not set                      CXL-AC9
//   185  the Upstream Port of a single-function device has an ACS capability               CXL-AC18
`timescale 1ps/1ps

module cxl_swdec #(
  parameter integer NDSP    = 2,
  parameter integer PORTNO0 = 1,
  parameter integer IO16    = 2,       // bit i set: Downstream Port i is a 16-bit I/O bridge (upper 16 bits registers read-only 0)
  parameter integer ENH     = 3,       // bit i set: Downstream Port i has the ACS Enhanced Capability
  parameter integer MTA_DSP = 3,       // bit i set: the DSP Memory Target Access Control field of Downstream Port i exists
  parameter integer MTA_USP = 3,       // bit i set: the USP Memory Target Access Control field of Downstream Port i exists
  parameter integer DSPBAR  = 3,       // bit i set: Downstream Port i has a 64 KB BAR 0 at offset 10h
  parameter integer NFN     = 3        // Functions of the Upstream Port's device (1: single function: no ACS capability; >1: Multi-Function Device)
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic        q_v,
  input  logic [3:0]  q_kind,
  input  logic [3:0]  q_port,
  input  logic [63:0] q_addr,
  input  logic [31:0] q_val,
  input  logic [15:0] q_aux,
  output logic        r_v,
  output logic [63:0] r_val
);
  localparam integer N = NDSP + 1;

  // register file, index 0 = Upstream Port
  logic [15:0] cmd  [0:N-1];
  logic [7:0]  pri  [0:N-1];
  logic [7:0]  sec  [0:N-1];
  logic [7:0]  sub  [0:N-1];
  logic [31:0] bar  [0:N-1];
  logic [7:0]  iob  [0:N-1];
  logic [7:0]  iol  [0:N-1];
  logic [15:0] iobu [0:N-1];
  logic [15:0] iolu [0:N-1];
  logic [15:0] mb   [0:N-1];
  logic [15:0] ml   [0:N-1];
  logic [15:0] pb   [0:N-1];
  logic [15:0] pl   [0:N-1];
  logic [31:0] pbu  [0:N-1];
  logic [31:0] plu  [0:N-1];
  logic        sta  [0:N-1];
  logic [15:0] bctl [0:N-1];   // Bridge Control (7.5.1.3.13): bit 2 ISA Enable, bit 3 VGA Enable, bit 4 VGA 16-bit Decode
  logic [15:0] xctl [0:N-1];   // Port Control Extensions (CXL 8.1.5.2): bit 2 Alt Memory and ID Space Enable, bit 3 Alt BME
  logic [7:0]  abb  [0:N-1];   // Alternate Bus Base / Limit
  logic [7:0]  abl  [0:N-1];
  logic [15:0] amb  [0:N-1];   // Alternate Memory Base / Limit
  logic [15:0] aml  [0:N-1];
  logic [15:0] apb  [0:N-1];   // Alternate Prefetchable Memory Base / Limit and upper 32 bits
  logic [15:0] apl  [0:N-1];
  logic [31:0] apbu [0:N-1];
  logic [31:0] aplu [0:N-1];
  logic [15:0] actl [0:N-1];   // ACS Control
  logic [31:0] aecv [0:N-1];   // Egress Control Vector
  // AER of the Downstream Ports
  logic [31:0] ues  [0:N-1];
  logic [31:0] uem  [0:N-1];
  logic [31:0] usev [0:N-1];
  logic [31:0] ces  [0:N-1];
  logic [31:0] cem  [0:N-1];
  logic [31:0] fep  [0:N-1];
  logic [31:0] hl0  [0:N-1];
  logic [31:0] hl1  [0:N-1];
  logic [31:0] hl2  [0:N-1];
  logic [31:0] hl3  [0:N-1];
  // the Functions of the Multi-Function Device of the Upstream Port (Function 0: Command / BAR 0 are the Upstream Port's header)
  logic [15:0] fcmd [0:7];
  logic [31:0] fbar [0:7];
  logic [15:0] fctl [0:7];
  logic [31:0] fecv [0:7];
  logic        fsta [0:7];

  integer k;
  initial begin
    for (k = 0; k < N; k = k + 1) begin
      cmd[k] = 0; pri[k] = 0; sec[k] = 0; sub[k] = 0; bar[k] = 0; iob[k] = 0; iol[k] = 0; iobu[k] = 0; iolu[k] = 0; mb[k] = 0; ml[k] = 0; pb[k] = 0; pl[k] = 0;
      pbu[k] = 0; plu[k] = 0; sta[k] = 0; bctl[k] = 0; xctl[k] = 0; abb[k] = 0; abl[k] = 0; amb[k] = 0; aml[k] = 0; apb[k] = 0; apl[k] = 0; apbu[k] = 0; aplu[k] = 0;
      actl[k] = 0; aecv[k] = 0;
      ues[k] = 0; uem[k] = 0; usev[k] = 0; ces[k] = 0; cem[k] = 32'h2000; fep[k] = 0; hl0[k] = 0; hl1[k] = 0; hl2[k] = 0; hl3[k] = 0;
    end
    for (k = 0; k < 8; k = k + 1) begin fcmd[k] = 0; fbar[k] = 0; fctl[k] = 0; fecv[k] = 0; fsta[k] = 0; end
    r_v = 0;
    r_val = 0;
  end

  function automatic logic is_io16(input integer p);
    is_io16 = (p >= 1) && ((IO16 >> (p - 1)) & 1);
  endfunction
  function automatic logic is_enh(input integer p);
    is_enh = (p >= 1) && ((ENH >> (p - 1)) & 1);
  endfunction
  function automatic logic has_mta_dsp(input integer p);
    has_mta_dsp = is_enh(p) && ((MTA_DSP >> (p - 1)) & 1);
  endfunction
  function automatic logic has_mta_usp(input integer p);
    has_mta_usp = is_enh(p) && ((MTA_USP >> (p - 1)) & 1);
  endfunction
  function automatic logic has_bar(input integer p);
    has_bar = (p == 0) || ((DSPBAR >> (p - 1)) & 1);
  endfunction

  // ---- windows (7.5.1.3.6 to 7.5.1.3.11, CXL 8.1.5.5 to 8.1.5.10): Address[19:0] of a base are 0 and of a limit F FFFFh (memory); Address[11:0] of an I/O base 000h, of a limit FFFh
  function automatic logic [63:0] np_base(input integer p);   np_base = {32'b0, mb[p], 16'b0};                    endfunction
  function automatic logic [63:0] np_lim(input integer p);    np_lim  = {32'b0, ml[p], 16'b0} | 64'hF_FFFF;       endfunction
  function automatic logic [63:0] pf_base(input integer p);   pf_base = {pbu[p], pb[p], 16'b0};                    endfunction
  function automatic logic [63:0] pf_lim(input integer p);    pf_lim  = {plu[p], pl[p], 16'b0} | 64'hF_FFFF;       endfunction
  function automatic logic [63:0] an_base(input integer p);   an_base = {32'b0, amb[p], 16'b0};                    endfunction
  function automatic logic [63:0] an_lim(input integer p);    an_lim  = {32'b0, aml[p], 16'b0} | 64'hF_FFFF;       endfunction
  function automatic logic [63:0] ap_base(input integer p);   ap_base = {apbu[p], apb[p], 16'b0};                  endfunction
  function automatic logic [63:0] ap_lim(input integer p);    ap_lim  = {aplu[p], apl[p], 16'b0} | 64'hF_FFFF;     endfunction
  function automatic logic [63:0] io_base(input integer p);   io_base = {32'b0, (is_io16(p) ? 16'b0 : iobu[p]), iob[p], 8'b0};   endfunction
  function automatic logic [63:0] io_lim(input integer p);    io_lim  = {32'b0, (is_io16(p) ? 16'b0 : iolu[p]), iol[p], 8'b0} | 64'hFFF; endfunction

  function automatic logic in_np(input integer p, input logic [63:0] a);
    in_np = (np_base(p) <= np_lim(p)) && (a >= np_base(p)) && (a <= np_lim(p));
  endfunction

  function automatic logic in_pf(input integer p, input logic [63:0] a);
    logic [63:0] x;
    x = (fault == 103 && pbu[p] == 0 && plu[p] == 0) ? {32'b0, a[31:0]} : a;
    in_pf = (pf_base(p) <= pf_lim(p)) && (x >= pf_base(p)) && ((fault == 102) ? (x <= (pf_lim(p) & ~64'hF_FFFF)) : (x <= pf_lim(p)));
  endfunction

  // the Alternate Memory and Alternate Prefetchable windows (functionally equivalent to the PCIe windows, 8.1.5.5 .. 8.1.5.10)
  function automatic logic in_alt(input integer p, input logic [63:0] a);
    logic [63:0] ln, lp;
    ln = (fault == 143) ? (an_lim(p) & ~64'hF_FFFF) : an_lim(p);
    lp = (fault == 143) ? (ap_lim(p) & ~64'hF_FFFF) : ap_lim(p);
    in_alt = ((an_base(p) <= an_lim(p)) && (a >= an_base(p)) && (a <= ln)) || ((ap_base(p) <= ap_lim(p)) && (a >= ap_base(p)) && (a <= lp));
  endfunction

  // VGA addresses (7.5.1.3.13): memory 000A_0000h .. 000B_FFFFh; I/O 3B0h .. 3BBh and 3C0h .. 3DFh of a 1 KB alias (10-bit decode) or with Address[15:10] = 0 (16-bit decode), first 64 KB
  function automatic logic vga_mem(input logic [63:0] a);
    vga_mem = (a >= 64'hA_0000) && (a <= 64'hB_FFFF);
  endfunction
  function automatic logic vga_io(input logic [63:0] a, input logic v16);
    logic [9:0] lo;
    lo = a[9:0];
    vga_io = (a < 64'h1_0000) && (!v16 || a < 64'h400) && ((lo >= 10'h3B0 && lo <= 10'h3BB) || (lo >= 10'h3C0 && lo <= 10'h3DF));
  endfunction
  // 7.5.1.3.13: the ISA addresses are the last 768 bytes of each 1 KB block of the first 64 KB
  function automatic logic isa_io(input logic [63:0] a);
    isa_io = (a < 64'h1_0000) && (a[9:0] >= 10'h100);
  endfunction

  logic ds_io;   // set while a downstream I/O request is decoded: the I/O decode faults 105 and 107 act on that path only
  initial ds_io = 0;

  function automatic logic in_io(input integer p, input logic [63:0] a);
    logic [63:0] x, b, l;
    x = a; b = io_base(p); l = io_lim(p);
    if (fault == 107 && ds_io && is_io16(p)) begin x = {48'b0, a[15:0]}; b = {48'b0, b[15:0]}; l = {48'b0, l[15:0]}; end
    in_io = (b <= l) && (x >= b) && ((fault == 105 && ds_io) ? (x <= (l & ~64'hFFF)) : (x <= l));
  endfunction

  // BAR 0 hit (Memory Space Enable, assigned, 64 KB)
  function automatic logic bar_hit(input integer p, input logic [63:0] a);
    bar_hit = has_bar(p) && cmd[p][1] && (bar[p] != 0) && (a >= {32'b0, bar[p]}) && (a < ({32'b0, bar[p]} + 64'h1_0000));
  endfunction

  // the port claims a memory address from its primary side: its windows with Memory Space Enable, the Alternate windows with Alt Memory and ID Space Enable (no Memory Space Enable
  // needed, 8.1.5.2), VGA addresses with VGA Enable and Memory Space Enable
  function automatic logic mem_hit(input integer p, input logic [63:0] a);
    logic alt_ok, vga_ok;
    alt_ok = (xctl[p][2] || fault == 140) && (cmd[p][1] || fault != 141) && in_alt(p, a);
    vga_ok = bctl[p][3] && fault != 154 && vga_mem(a) && (cmd[p][1] || fault == 155);
    mem_hit = (cmd[p][1] && (in_np(p, a) || in_pf(p, a))) || alt_ok || vga_ok;
  endfunction

  // the port claims an I/O address from its primary side: a VGA address with VGA Enable and I/O Space Enable (independent of the window and of ISA Enable), the window with I/O Space
  // Enable except the ISA addresses under ISA Enable
  function automatic logic io_claims(input integer p, input logic [63:0] a, input logic gate_off);
    logic v16, isa_blk;
    v16 = bctl[p][4] && fault != 156;
    isa_blk = bctl[p][2] && fault != 151 && ((fault == 152) ? (a < 64'h1_0000 && a[9:0] < 10'h100) : isa_io(a));
    if (bctl[p][3] && fault != 154 && vga_io(a, v16) && (cmd[p][0] || gate_off || fault == 155)) io_claims = 1'b1;
    else if (!(cmd[p][0] || gate_off) || !in_io(p, a)) io_claims = 1'b0;
    else io_claims = !isa_blk;
  endfunction

  // ---- ACS capability of a Downstream Port (7.7.11): controls 0..6 implemented (+ I/O Request Blocking, Unclaimed Request Redirect and the Memory Target Access fields that
  // exist with the Enhanced Capability), Egress Control Vector Size 8
  function automatic logic [31:0] ecv_mask(input integer p);
    ecv_mask = 32'hFF & ~(32'b1 << (PORTNO0 + p - 1));
  endfunction
  function automatic logic [15:0] ctl_mask(input integer p);
    ctl_mask = (fault == 130) ? 16'h1FFF : (16'h007F | (is_enh(p) ? (16'h1080 | (has_mta_dsp(p) ? 16'h0300 : 16'h0) | (has_mta_usp(p) ? 16'h0C00 : 16'h0)) : 16'h0));
  endfunction

  // ---- Multi-Function Device Functions: ACS controls Request Redirect, Completion Redirect, Egress Control, Direct Translated P2P; Egress Control Vector Size 8
  function automatic logic [15:0] fctl_mask();
    fctl_mask = 16'h006C | ((fault == 181) ? 16'h0001 : 16'h0);
  endfunction
  function automatic logic [31:0] fn_cmd(input integer g);
    fn_cmd = (g == 0) ? {16'b0, cmd[0]} : {16'b0, fcmd[g]};
  endfunction
  function automatic logic [31:0] fn_bar(input integer g);
    fn_bar = (g == 0) ? bar[0] : fbar[g];
  endfunction

  // ---- configuration header read of port p at byte offset off
  function automatic logic [31:0] hdr_rd(input integer p, input logic [11:0] off);
    logic [31:0] v;
    v = 0;
    case (off)
      12'h000: v = (p == 0) ? 32'h0A00_1E98 : {16'h0A10 + p[15:0] - 16'd1, 16'h1E98};
      12'h004: v = {(p == 0 && NFN > 1 && fsta[0]) ? 5'b00001 : 5'b0, 11'b0, cmd[p]};
      12'h008: v = 32'h0604_0000;
      12'h00C: v = 32'h0001_0000;
      12'h010: v = has_bar(p) ? bar[p] : 32'b0;
      12'h018: v = {8'b0, sub[p], sec[p], pri[p]};
      12'h01C: v = {4'b0, sta[p], 11'b0, ((p >= 1 && is_io16(p)) ? 8'h00 : 8'h01) | iol[p], ((p >= 1 && is_io16(p)) ? 8'h00 : 8'h01) | iob[p]};
      12'h020: v = {ml[p], mb[p]};
      12'h024: v = {pl[p] | ((fault == 109 && p == 1) ? 16'h0 : 16'h1), pb[p] | ((fault == 109 && p == 1) ? 16'h0 : 16'h1)};
      12'h028: v = pbu[p];
      12'h02C: v = plu[p];
      12'h030: v = (is_io16(p) && fault != 110) ? 32'b0 : {iolu[p], iobu[p]};
      12'h03C: v = {bctl[p], 16'b0};
      // the first extended capability: ACS of a Downstream Port (next: AER at 140h); of the Upstream Port of a single-function device a Null Extended Capability (next: the DVSEC at
      // 200h, 7.9.28), of a Multi-Function Device's Function 0 the ACS capability of the Functions
      12'h100: v = (p >= 1) ? 32'h1401_000D : (NFN > 1) ? 32'h0001_000D : (fault == 185) ? 32'h2001_000D : 32'h2000_0000;
      12'h104: v = (p >= 1) ? {actl[p], 8'h08, is_enh(p) ? 8'hFF : 8'h7F} : (NFN > 1) ? {fctl[0], 16'h086C} : 32'b0;
      12'h108: v = (p >= 1) ? aecv[p] : (NFN > 1) ? fecv[0] : 32'b0;
      // AER of a Downstream Port (7.8.4)
      12'h140: v = (p >= 1) ? 32'h2002_0001 : 32'b0;
      12'h144: v = (p >= 1) ? ues[p] : 32'b0;
      12'h148: v = (p >= 1) ? uem[p] : 32'b0;
      12'h14C: v = (p >= 1) ? usev[p] : 32'b0;
      12'h150: v = (p >= 1) ? ces[p] : 32'b0;
      12'h154: v = (p >= 1) ? cem[p] : 32'b0;
      12'h158: v = (p >= 1) ? fep[p] : 32'b0;
      12'h15C: v = (p >= 1) ? hl0[p] : 32'b0;
      12'h160: v = (p >= 1) ? hl1[p] : 32'b0;
      12'h164: v = (p >= 1) ? hl2[p] : 32'b0;
      12'h168: v = (p >= 1) ? hl3[p] : 32'b0;
      // CXL DVSEC for Ports (8.1.5)
      12'h200: v = 32'h0001_0023;
      12'h204: v = {12'h028, 4'h0, 16'h1E98};
      12'h208: v = 32'h0000_0003;
      12'h20C: v = {abl[p], abb[p], xctl[p]};
      12'h210: v = {aml[p], amb[p]};
      12'h214: v = {apl[p], apb[p]};
      12'h218: v = apbu[p];
      12'h21C: v = aplu[p];
      default: v = 0;
    endcase
    hdr_rd = v;
  endfunction

  // configuration read of Function g >= 1 of the Upstream Port's device
  function automatic logic [31:0] fn_rd(input integer g, input logic [11:0] off);
    logic [31:0] v;
    v = 0;
    case (off)
      12'h004: v = {fsta[g] ? 5'b00001 : 5'b0, 11'b0, fcmd[g]};
      12'h010: v = fbar[g];
      12'h100: v = 32'h0001_000D;
      12'h104: v = {fctl[g], 16'h086C};
      12'h108: v = fecv[g];
      default: v = 0;
    endcase
    fn_rd = v;
  endfunction

  // ---- registers written by the query below (blocking temporaries)
  integer      cls;       // class of the reply
  integer      prt;       // port field
  integer      st;        // status field (255 = none)
  integer      t0;
  logic [31:0] rdata;
  integer      p_h;       // header selected by a configuration request
  integer      g_h;       // Function selected by a configuration request
  integer      d;
  integer      ing;       // ingress index (1-based)
  logic        found;
  logic        viol;
  logic [63:0] ad;
  logic [7:0]  bus;
  logic [4:0]  dev;
  logic [11:0] off;
  logic        type1, wr, io, posted, ro, msg, wide, iowr;
  logic [1:0]  at;
  logic [15:0] rid;
  logic [7:0]  rbus;
  integer      tgt;       // target of an Upstream TLP: -1 upstream, 0 Upstream Port BAR, j >= 1 Downstream Port j (kind -2 - j: BAR 0 of Downstream Port j)
  integer      mta;       // Memory Target Access Control field of the ingress port
  logic        e, r, v, bit_, alt, bme;
  logic [31:0] w;
  integer      peer_idx;
  logic [31:0] h0, h1, h2, h3;
  logic [9:0]  len;
  logic [3:0]  fbe;
  logic [7:0]  tag, mcode;
  logic        pending, nonfatal, stop;
  integer      src, dst;

  always @(posedge clk) begin
    r_v <= 1'b0;
    if (rst_n && q_v) begin
      cls = 0; prt = 0; st = 255; t0 = 0; rdata = 32'b0; viol = 0;
      ad = q_addr;
      case (q_kind)
        // ------------------------------------------------------------------------------------------------------------ configuration request (7.3.3)
        4'd1: begin
          bus = q_addr[7:0]; dev = q_addr[12:8]; g_h = q_addr[15:13]; type1 = q_addr[16]; wr = q_addr[17]; off = q_addr[43:32];
          p_h = -1;
          if (!type1) begin
            // a Type 0 request to the Upstream Port's bus and Device 0: the Functions of the device are selected by the Function Number
            if (bus == pri[0] && dev == 0 && g_h < NFN) begin cls = 1; prt = g_h; p_h = 0; end
          end else if (bus == sec[0]) begin
            if (dev < NDSP) begin cls = 5; prt = dev; p_h = dev + 1; end
          end else begin
            found = 0;
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && sec[d+1] != 0 && bus >= sec[d+1] && bus <= sub[d+1]) begin
                found = 1; cls = 2; prt = d; t0 = (bus == sec[d+1]) ? 1 : 0;
              end
            end
            // CXL 8.1.5.3: the Upstream Port and a Downstream Port both claim the bus numbers of their Alternate Bus range when their alternate decoders are enabled: the request is
            // forwarded unchanged (Type 1, Figure 9-11)
            if (!found && (xctl[0][2] || fault == 144) && bus >= abb[0] && bus <= abl[0]) begin
              for (d = 0; d < NDSP; d = d + 1) begin
                if (!found && (xctl[d+1][2] || fault == 144) && bus >= abb[d+1] && ((fault == 145) ? (bus < abl[d+1]) : (bus <= abl[d+1]))) begin
                  found = 1; cls = 2; prt = d; t0 = (fault == 146) ? 1 : 0;
                end
              end
            end
          end
          if (p_h >= 0) begin
            if (wr) begin
              w = q_val;
              if (p_h == 0 && g_h != 0) begin
                // Function g of the Multi-Function Device
                case (off)
                  12'h004: begin fcmd[g_h] = w[15:0] & 16'h7; if (w[27]) fsta[g_h] = 1'b0; end
                  12'h010: fbar[g_h] = w & 32'hFFFF_F000;
                  12'h104: fctl[g_h] = w[31:16] & fctl_mask();
                  12'h108: fecv[g_h] = w & 32'hFF & ((fault == 182) ? 32'hFF : ~(32'b1 << g_h));
                  default: ;
                endcase
              end else if (p_h == 0 && NFN > 1 && off == 12'h104) begin
                fctl[0] = w[31:16] & fctl_mask();
              end else if (p_h == 0 && NFN > 1 && off == 12'h108) begin
                fecv[0] = w & 32'hFF & ((fault == 182) ? 32'hFF : ~32'b1);
              end else if (p_h >= 1 && off >= 12'h100 && off < 12'h140) begin
                // ACS Extended Capability of a Downstream Port
                if (off == 12'h104) actl[p_h] = w[31:16] & ctl_mask(p_h);
                else if (off == 12'h108) aecv[p_h] = w & ((fault == 131) ? 32'hFF : ecv_mask(p_h));
              end else if (p_h >= 1 && off >= 12'h140 && off < 12'h200) begin
                // AER: Status bits RW1CS, Mask / Severity RWS (only the ACS Violation bit 21 and the Advisory Non-Fatal Error bit 13 are implemented); First Error Pointer and Header Log ROS
                case (off)
                  12'h144: if (fault != 173) ues[p_h] = ues[p_h] & ~(w & 32'h0020_0000);
                  12'h148: if (fault != 174) uem[p_h] = w & 32'h0020_0000;
                  12'h14C: usev[p_h] = w & 32'h0020_0000;
                  12'h150: ces[p_h] = ces[p_h] & ~(w & 32'h0000_2000);
                  12'h154: cem[p_h] = w & 32'h0000_2000;
                  default: ;
                endcase
              end else begin
                case (off)
                  12'h004: begin
                    cmd[p_h] = w[15:0] & 16'h7;
                    if (p_h == 0 && NFN > 1 && w[27]) fsta[0] = 1'b0;
                  end
                  12'h010: if (has_bar(p_h)) bar[p_h] = w & 32'hFFFF_0000;
                  12'h018: begin pri[p_h] = w[7:0]; sec[p_h] = w[15:8]; sub[p_h] = w[23:16]; end
                  12'h01C: begin iob[p_h] = w[7:0] & 8'hF0; iol[p_h] = w[15:8] & 8'hF0; if (w[27]) sta[p_h] = 1'b0; end
                  12'h020: begin mb[p_h] = w[15:0] & 16'hFFF0; ml[p_h] = w[31:16] & 16'hFFF0; end
                  12'h024: begin pb[p_h] = w[15:0] & 16'hFFF0; pl[p_h] = w[31:16] & 16'hFFF0; end
                  12'h028: pbu[p_h] = w;
                  12'h02C: plu[p_h] = w;
                  12'h030: if (!is_io16(p_h) || fault == 110) begin iobu[p_h] = w[15:0]; iolu[p_h] = w[31:16]; end
                  12'h03C: begin bctl[p_h] = w[31:16] & 16'h001F; if (fault == 157) bctl[p_h] = bctl[p_h] & ~16'h0010; end
                  12'h20C: begin
                    xctl[p_h] = w[15:0] & 16'h400F;
                    if (fault == 149) xctl[p_h] = xctl[p_h] & ~16'h000C;
                    abb[p_h] = w[23:16]; abl[p_h] = w[31:24];
                  end
                  12'h210: begin amb[p_h] = w[15:0] & ((fault == 150) ? 16'hFFFF : 16'hFFF0); aml[p_h] = w[31:16] & 16'hFFF0; end
                  12'h214: begin apb[p_h] = w[15:0] & 16'hFFF0; apl[p_h] = w[31:16] & 16'hFFF0; end
                  12'h218: apbu[p_h] = w;
                  12'h21C: aplu[p_h] = w;
                  default: ;
                endcase
              end
            end else begin
              if (p_h == 0 && g_h != 0) rdata = fn_rd(g_h, off);
              else if (p_h == 0 && NFN > 1 && off == 12'h004) rdata = {fsta[0] ? 5'b00001 : 5'b0, 11'b0, cmd[0]};
              else rdata = hdr_rd(p_h, off);
            end
          end
        end
        // ------------------------------------------------------------------------------------------------------------ memory request from the Upstream link (2.2.4.1, 7.5.1.3.8 to 7.5.1.3.10)
        4'd2: begin
          if (q_aux[0] && q_addr[63:32] == 0) begin cls = 254; end
          else if (bar_hit(0, ad)) cls = 1;
          else if (!mem_hit(0, ad)) begin cls = 0; end
          else begin
            found = 0;
            // BAR 0 of a Downstream Port is its own function: the request is not forwarded behind its link
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && bar_hit(d+1, ad)) begin
                found = 1;
                if (fault == 158) begin cls = 2; prt = d; end
                else begin cls = 6; prt = d; end
              end
            end
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && mem_hit(d+1, ad)) begin
                found = 1; cls = 2; prt = d;
                if (fault == 100 && !in_pf(d+1, ad) && !(in_alt(d+1, ad) && xctl[d+1][2])) prt = (d + 1) % NDSP;
                if (fault == 101 && in_pf(d+1, ad) && !in_np(d+1, ad)) prt = (d + 1) % NDSP;
                if (fault == 142 && !in_np(d+1, ad) && !in_pf(d+1, ad) && in_alt(d+1, ad)) prt = (d + 1) % NDSP;
              end
            end
          end
          if (cls == 0 && fault == 99) begin cls = 2; prt = 0; end
        end
        // ------------------------------------------------------------------------------------------------------------ I/O request (7.5.1.3.6)
        4'd3: begin
          ad = {32'b0, q_addr[31:0]};
          ds_io = 1;
          if (io_claims(0, ad, fault == 108)) begin
            found = 0;
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && io_claims(d+1, ad, fault == 108)) begin
                found = 1; cls = 2; prt = d;
                if (fault == 104) prt = (d + 1) % NDSP;
              end
            end
          end
          if (cls == 0 && fault == 106) begin cls = 2; prt = 0; end
          ds_io = 0;
        end
        // ------------------------------------------------------------------------------------------------------------ Upstream Request at a Downstream Port (7.5.1.1.3, 6.12, 8.1.5.2)
        4'd4: begin
          ing = q_port + 1;
          rid = q_val[15:0]; rbus = rid[15:8]; at = q_aux[1:0]; io = q_aux[2]; posted = q_aux[3]; msg = q_aux[4]; wide = q_aux[5]; iowr = q_aux[6]; tag = q_aux[14:7];
          fbe = q_val[19:16]; len = q_val[29:20]; mcode = q_val[27:20];
          viol = 0; tgt = -1; peer_idx = 0;
          // Bus Master Enable gates Memory and I/O Requests (not Messages); a requester inside the Alternate Bus range follows Alt BME while the alternate decoders are enabled (8.1.5.2)
          alt = (fault == 147) ? 1'b0 : (xctl[ing][2] && ((fault == 148) || (rbus >= abb[ing] && rbus <= abl[ing])));
          bme = alt ? xctl[ing][3] : cmd[ing][2];
          if (!msg && !bme && fault != 111) begin
            cls = 0; st = posted ? 255 : 1;
          end else begin
            // Source Validation (Requests and Messages), Translation Blocking, I/O Request Blocking
            if (actl[ing][0] && !(msg ? (fault == 166) : (fault == 120)) && !(rbus >= sec[ing] && ((fault == 121) ? (rbus < sub[ing]) : (rbus <= sub[ing])))) viol = 1;
            if (!viol && !msg && !io && actl[ing][1] && fault != 122 && at != 0) viol = 1;
            if (!viol && !msg && io && actl[ing][7] && is_enh(ing) && fault != 160) viol = 1;
            if (!viol && msg) cls = 3;
            if (!viol && !msg) begin
              // 7.5.1.3.13 secondary to primary: the last 768 bytes of each 1 KB are forwarded Upstream under ISA Enable, VGA addresses are blocked (undefined here: no verdict)
              if (io && bctl[ing][3] && fault != 154 && vga_io(q_addr, bctl[ing][4] && fault != 156)) begin cls = 254; st = posted ? 255 : 1; end
              else if (io && bctl[ing][2] && fault != 153 && fault != 151 && isa_io(q_addr)) cls = 3;
              else if (!io && bctl[ing][3] && fault != 154 && vga_mem(q_addr)) begin cls = 254; st = posted ? 255 : 1; end
              else begin
                // routing target
                found = 0;
                if (io) begin
                  for (d = 0; d < NDSP; d = d + 1) if (!found && io_claims(d+1, q_addr, 1'b0)) begin found = 1; tgt = d + 1; end
                end else begin
                  if (bar_hit(0, ad)) begin found = 1; tgt = 0; end
                  for (d = 0; d < NDSP; d = d + 1) if (!found && bar_hit(d+1, ad)) begin found = 1; tgt = -2 - (d + 1); end
                  for (d = 0; d < NDSP; d = d + 1) if (!found && mem_hit(d+1, ad)) begin found = 1; tgt = d + 1; end
                end
                if (tgt == -1) begin
                  // Unclaimed Request Redirect (6.12.4): a Memory Request inside the Upstream Port's window that no Downstream Port claims
                  if (!io && is_enh(ing) && mem_hit(0, ad)) begin
                    if ((actl[ing][12] && fault != 165) || fault == 164) cls = 3;
                    else begin cls = 0; st = posted ? 255 : 1; end
                  end else cls = 3;
                end else if (tgt == 0 || tgt <= -3) begin
                  // BAR 0 of the Upstream Port / of a Downstream Port: no peer-to-peer Request, the Memory Target Access controls decide: 00b delivered, 01b ACS Violation, 10b Upstream
                  if (tgt == 0) mta = has_mta_usp(ing) ? actl[ing][11:10] : 0;
                  else mta = has_mta_dsp(ing) ? actl[ing][9:8] : 0;
                  if (mta == 1 && !(tgt == 0 ? (fault == 163) : (fault == 161))) viol = 1;
                  else if (mta == 2 && !(tgt == 0 ? (fault == 163) : (fault == 161))) cls = 3;
                  else if (mta == 3) begin cls = 254; st = posted ? 255 : 1; end
                  else if (tgt == 0) cls = 1;
                  else begin cls = 6; prt = -2 - tgt - 1; end
                  if (viol && tgt <= -3 && fault == 162) begin viol = 0; cls = 3; end
                end else if (tgt == ing) begin
                  if (actl[ing][4] && fault != 126) cls = 3;
                  else begin cls = 254; st = posted ? 255 : 1; end   // undefined by the specification (6.12.1.1): the Rust side does not judge it
                end else begin
                  peer_idx = tgt - 1;
                  if (!io && actl[ing][6] && fault != 129 && at == 2) begin cls = 2; prt = peer_idx; end
                  else begin
                    e = actl[ing][5] && fault != 127;
                    r = actl[ing][2];
                    bit_ = ((aecv[ing] >> (PORTNO0 + tgt - 1)) & 1) != 0;
                    v = (fault == 128) ? !bit_ : bit_;
                    if (!e && !r) begin
                      if (fault == 112) cls = 3; else begin cls = 2; prt = peer_idx; end
                    end else if (!e && r) begin
                      if (fault == 123 && !actl[ing][5]) begin cls = 2; prt = peer_idx; end else cls = 3;
                    end else if (e && !r && v) viol = 1;
                    else if (e && !r && !v) begin cls = 2; prt = peer_idx; end
                    else if (e && r && v) cls = 3;
                    else begin cls = 2; prt = peer_idx; end
                  end
                end
              end
            end
            if (viol) begin
              cls = 4; st = posted ? 255 : ((fault == 133) ? 1 : 4);
              if (fault == 132 && !posted) st = 255;
              // 6.12.5: Signaled Target Abort of the port, and the logging in its AER capability (6.2.4)
              if (fault != 134) sta[ing] = 1'b1;
              if (msg) begin h0 = {8'h30, 8'h0, 16'b0}; h1 = {rid, tag, mcode}; h2 = 0; h3 = 0; end
              else begin
                h0 = {(io ? (iowr ? 8'h42 : 8'h02) : ((posted ? 8'h40 : 8'h00) | (wide ? 8'h20 : 8'h00))), 14'b0, len};
                h1 = {rid, tag, (len > 1) ? {4'hF, fbe} : {4'h0, fbe}};
                if (!io && wide) begin h2 = q_addr[63:32]; h3 = {q_addr[31:2], 2'b00}; end
                else begin h2 = {q_addr[31:2], 2'b00}; h3 = 0; end
              end
              if (fault == 172) h1 = h1 ^ 32'h0100_0000;
              nonfatal = !usev[ing][21];
              stop = 0;
              if (!posted && nonfatal) begin
                if (fault != 168) ces[ing] = ces[ing] | 32'h2000;
                if (cem[ing][13] && fault != 169) stop = 1;
              end
              if (!stop) begin
                pending = ues[ing][fep[ing][4:0]];
                if (fault != 167) ues[ing] = ues[ing] | 32'h0020_0000;
                if ((!uem[ing][21] || fault == 170) && (!pending || fault == 171)) begin
                  fep[ing] = 21; hl0[ing] = h0; hl1[ing] = h1; hl2[ing] = h2; hl3[ing] = h3;
                end
              end
            end
          end
        end
        // ------------------------------------------------------------------------------------------------------------ Upstream Completion (routed by Requester ID)
        4'd5: begin
          ing = q_port + 1;
          rbus = q_val[15:8]; ro = q_aux[0];
          found = 0; tgt = -1;
          for (d = 0; d < NDSP; d = d + 1) if (!found && sec[d+1] != 0 && rbus >= sec[d+1] && rbus <= sub[d+1]) begin found = 1; tgt = d + 1; end
          if (tgt == -1) cls = 3;
          else if (tgt == ing) begin
            if (actl[ing][4] && fault != 126) cls = 3; else cls = 254;
          end else begin
            if (actl[ing][3] && fault != 124 && (!ro || fault == 125)) cls = 3;
            else begin cls = 2; prt = tgt - 1; end
          end
        end
        // ------------------------------------------------------------------------------------------------------------ Multi-Function Device Request (6.12.1.2, Table 6-11 with the vector bit of the target Function)
        4'd6: begin
          src = q_port; at = q_aux[1:0]; posted = q_aux[3];
          found = 0; tgt = 0;
          for (d = 0; d < NFN; d = d + 1) begin
            if (!found && fn_cmd(d) & 32'h2 && fn_bar(d) != 0 && q_addr >= {32'b0, fn_bar(d)} && q_addr < {32'b0, fn_bar(d)} + 64'h1000) begin found = 1; tgt = d; end
          end
          if (!found) begin
            if (fault == 178) begin cls = 2; prt = 0; end else cls = 3;
          end else if (tgt == src) cls = 254;
          else if (fctl[src][6] && fault != 177 && at == 2) begin cls = 2; prt = tgt; end
          else begin
            e = fctl[src][5] && fault != 176;
            r = fctl[src][2] && fault != 175;
            v = fecv[src][tgt];
            if (!e && !r) begin cls = 2; prt = tgt; end
            else if (!e && r) cls = 3;
            else if (e && !r && v) begin
              cls = 4; st = posted ? 255 : ((fault == 183) ? 255 : 4);
              if (fault != 184) fsta[src] = 1'b1;
            end
            else if (e && !r && !v) begin cls = 2; prt = tgt; end
            else if (e && r && v) cls = 3;
            else begin cls = 2; prt = tgt; end
          end
        end
        // ------------------------------------------------------------------------------------------------------------ Multi-Function Device Completion (Completion Redirect, Relaxed Ordering)
        4'd7: begin
          src = q_port; dst = q_val[7:0]; ro = q_aux[0];
          if (dst >= NFN) cls = 3;
          else if (fctl[src][3] && fault != 179 && (!ro || fault == 180)) cls = 3;
          else begin cls = 2; prt = dst; end
        end
        default: cls = 0;
      endcase
      r_val <= {rdata, 7'b0, t0[0], st[7:0], prt[7:0], cls[7:0]};
      r_v <= 1'b1;
    end
  end
endmodule
