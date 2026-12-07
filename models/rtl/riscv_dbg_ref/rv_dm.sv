// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// rv_dm: a RISC-V Debug Module (External Debug Support 0.13.2, chapter 3) for NH harts (rv_hart_stub), a 16 KiB RAM at 0x8000_0000 and a
// system bus access block. DMI slave: a request is one clock of dmi_valid; the read data is combinational (same clock). It implements:
//   dmcontrol (haltreq, resumereq, hartreset, ackhavereset, hasel, hartsel [HSL bits], setresethaltreq, clrresethaltreq, ndmreset,
//   dmactive), dmstatus, hartinfo (0), haltsum0, hawindowsel / hawindow (one 32-bit window: the hart array of NH <= 32 harts needs a single window, so
//   hawindowsel has no implemented bits and reads 0), abstractcs (datacount 2, progbufsize PBS),
//   command (Access Register on GPRs / dcsr / dpc / mscratch / misa / mhartid with aarsize 2 and aarpostincrement; Access Memory
//   with aamsize 0..2 and aampostincrement; Quick Access and the execution of the program buffer (postexec) are not implemented:
//   cmderr 2), abstractauto (data0, data1 and the PBS program buffer words), data0, data1, progbuf0 .. progbuf(PBS-1) (registers: they
//   read back, are guarded by the busy error and trigger abstractauto; impebreak is 1 when PBS is 1), authentication (AUTH_KEY != 0:
//   the DM is locked until the key is written to authdata; a locked DM reads 0 except dmstatus, dmcontrol.dmactive and authdata and
//   ignores every write except dmcontrol.dmactive and authdata; authbusy for 4 clocks after a write of authdata),
//   sbcs / sbaddress0 / sbdata0 (8, 16, 32 bit accesses, readonaddr, readondata, autoincrement, sberror, sbbusyerror).
// Not implemented (reads 0, writes ignored): confstrptr, nextdm, haltsum1-3.
// Timing: an abstract command executes CMD_LAT clocks after it is accepted, a system bus access SB_LAT clocks; a halted hart resumes one
// clock after resumereq. The state a checker needs (the "probe": cmderr, busy, halted harts, bus access counters, selection) and the
// events (hart halt / resume strobes, system bus accesses) are exported.
//
// fault (simulation only, selected by the testbench with +FAULT=n; each is caught by one rule of docs/ref/riscv-debug/rules.md):
//   1 haltreq ignored (R1)         2 resumereq resumes with haltreq (R3)      3 dpc wrong (C1)           4 cause wrong (C2)
//   5 step runs two instructions (C3)   6 resume at dpc + 4 (C4)               7 command starts while cmderr set (A1)
//   8 cmdtype 7 accepted (A4)      9 data0 write lost (A7)                    10 sbaccess 4 performed (S5)
//   11 sbautoincrement ignored (S9)  12 reset does not set havereset (R4)      13 haltsum0 inverted (M13)
//   14 dmstatus.version 0 (M1)     15 datacount reads 13 (A10)                16 dmstatus reports halted harts running (M4)
//   17 sbreadonaddr ignored (S6)   18 sberror clears on a read of sbcs (S3)   19 ackhavereset ignored (R5)
//   20 haltreq reads back (M10)    21 register 0x7f reads 0xdead (M11)        22 xdebugver 0 in Debug Mode (C5)
//   23 halt-on-reset ignored (R6)  24 resumereq ignored (R2)                  25 sbdata0 write goes to sbaddress + 4 (S7)
//   26 sbreadondata ignored (S8)   27 dmactive = 0 keeps data0 and cmderr (M8)
//   28 a failing command overwrites a non-zero cmderr (A2)                    29 a data0 write while busy sets no cmderr (A3)
//   30 aarsize 5 accepted (A5)     31 a transfer to a register that does not exist is accepted (A6)
//   32 a started command never completes (A8)    33 an access to data0 does not trigger abstractauto (A9)
//   34 sbcs.sbversion 5 (S1)       35 a bus access request while busy sets no sbbusyerror (S2)
//   36 a bus access starts while sberror is set (S4)   37 dmstatus reserved bit 21 reads 1 (M2)
//   38 dmstatus.anyhalted reads 0 while allhalted is 1 (M3)    39 dmstatus.{all,any}resumeack read 0 (M5)
//   40 impebreak reads 0 although PBS is 1 (M6)   41 a locked DM reads data0 | 0xa5a5 (M7)
//   42 dmcontrol.hartsel reads back a bit that was not written (M9)   43 hawindow reads bit 31 set (M12)

module rv_dm #(
  parameter int NH = 2,
  parameter int HSL = 2,
  parameter int CMD_LAT = 2,
  parameter int SB_LAT = 2,
  parameter int PBS = 0,
  parameter logic [31:0] AUTH_KEY = 32'd0
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic        dmi_valid,
  input  logic        dmi_write,
  input  logic [6:0]  dmi_addr,
  input  logic [31:0] dmi_wdata,
  output logic [31:0] dmi_rdata,
  input  logic [5:0]  fault,
  // probe
  output logic        p_cmd_busy,
  output logic [31:0] p_cmd_starts,
  output logic        p_sb_busy,
  output logic [31:0] p_sb_accesses,
  output logic [2:0]  p_cmderr,
  output logic [2:0]  p_sberror,
  output logic        p_sbbusyerror,
  output logic [31:0] p_sbaddr,
  output logic [NH-1:0] p_halted,
  output logic [NH-1:0] p_resumeack,
  output logic [NH-1:0] p_havereset,
  output logic [NH-1:0] p_available,
  output logic [19:0] p_hartsel,
  output logic        p_hasel,
  output logic [NH-1:0] p_hamask,
  output logic        p_dmactive,
  output logic        p_authenticated,
  // hart events and state
  output logic [NH-1:0] ev_halt,
  output logic [NH-1:0] ev_resume,
  output logic [NH*3-1:0] h_reason,
  output logic [NH*32-1:0] h_dcsr,
  output logic [NH*32-1:0] h_dpc,
  output logic [NH*32-1:0] h_pc,
  output logic [NH*32-1:0] h_instret,
  // system bus access event
  output logic        sb_ev,
  output logic        sb_ev_write,
  output logic        sb_ev_ok,
  output logic [31:0] sb_ev_addr,
  output logic [31:0] sb_ev_data,
  output logic [3:0]  sb_ev_size
);
  localparam logic [6:0] A_DATA0 = 7'h04, A_DATA1 = 7'h05, A_DMCONTROL = 7'h10, A_DMSTATUS = 7'h11, A_HARTINFO = 7'h12,
                         A_HAWINDOWSEL = 7'h14, A_HAWINDOW = 7'h15, A_ABSTRACTCS = 7'h16, A_COMMAND = 7'h17, A_ABSTRACTAUTO = 7'h18,
                         A_AUTHDATA = 7'h30, A_SBCS = 7'h38, A_SBADDRESS0 = 7'h39, A_SBDATA0 = 7'h3c, A_HALTSUM0 = 7'h40;
  localparam logic [31:0] RAM_BASE = 32'h8000_0000;
  localparam logic [31:0] AA_MASK = 32'h3 | (((32'd1 << PBS) - 32'd1) << 16);

  // ------------------------------------------------------------------------------------------------------------ state
  logic dmactive, hasel, hartreset_q, ndmreset_q;
  logic [19:0] hartsel;
  logic [NH-1:0] hamask, haltreq, rhr, hartreset_set, resume_pulse;
  logic [31:0] data0, data1, last_cmd, aauto;
  logic [31:0] progbuf [0:15];
  logic authenticated, auth_pending;
  logic [2:0] auth_cnt;
  logic [2:0] cmderr;
  logic ex_busy;
  logic [31:0] ex_cmd;
  int ex_wait, ex_hart;
  logic [31:0] cmd_starts;
  // system bus
  logic sb_readonaddr, sb_autoinc, sb_readondata, sbbusyerror, sb_busy, sb_wr, sb_inc;
  logic [2:0] sb_access, sberror;
  logic [31:0] sbaddr, sbdata0, sb_accesses;
  int sb_wait;
  logic [31:0] ram [0:4095];
  logic [NH-1:0] havereset;

  // harts
  logic [NH-1:0] h_halted, h_resumeack, h_inreset;
  logic [NH-1:0] acc_valid_h;
  logic [31:0] acc_rdata_h [0:NH-1];
  logic [NH-1:0] acc_ok_h;
  logic [31:0] acc_wdata;
  logic [15:0] acc_regno;
  logic acc_write;
  wire [NH-1:0] hart_reset_v = {NH{ndmreset_q}} | (hartreset_set & {NH{hartreset_q}});

  function automatic logic [3:0] hfault(input logic [5:0] f);
    case (f)
      6'd1: hfault = 4'd1;
      6'd3: hfault = 4'd2;
      6'd4: hfault = 4'd3;
      6'd5: hfault = 4'd4;
      6'd6: hfault = 4'd5;
      6'd22: hfault = 4'd6;
      6'd23: hfault = 4'd7;
      default: hfault = 4'd0;
    endcase
  endfunction

  for (genvar h = 0; h < NH; h++) begin : g_hart
    logic [31:0] pc_h, dpc_h, dcsr_h, ir_h;
    logic [2:0] reason_h;
    rv_hart_stub #(.HARTID(h)) u_hart (
      .clk(clk), .rst_n(rst_n), .hart_reset(hart_reset_v[h]), .haltreq(haltreq[h]), .resethaltreq(rhr[h]), .resume_pulse(resume_pulse[h]),
      .fault_h(hfault(fault)),
      .acc_valid(acc_valid_h[h]), .acc_write(acc_write), .acc_regno(acc_regno), .acc_wdata(acc_wdata), .acc_rdata(acc_rdata_h[h]), .acc_ok(acc_ok_h[h]),
      .halted(h_halted[h]), .resumeack(h_resumeack[h]), .in_reset(h_inreset[h]),
      .pc(pc_h), .dpc(dpc_h), .dcsr(dcsr_h), .instret(ir_h), .reason(reason_h), .ev_halt(ev_halt[h]), .ev_resume(ev_resume[h])
    );
    assign h_pc[h*32 +: 32] = pc_h;
    assign h_dpc[h*32 +: 32] = dpc_h;
    assign h_dcsr[h*32 +: 32] = dcsr_h;
    assign h_instret[h*32 +: 32] = ir_h;
    assign h_reason[h*3 +: 3] = reason_h;
  end

  // --------------------------------------------------------------------------------------------------------- selection
  logic [NH-1:0] member;
  always_comb begin
    for (int h = 0; h < NH; h++) member[h] = (hartsel == h) || (hasel && hamask[h]);
  end
  wire ne_member = (hartsel >= NH);

  // ----------------------------------------------------------------------------------------------------------- dmstatus
  logic [31:0] dmstatus;
  always_comb begin
    int n_mem, n_ex, c_halt, c_run, c_un, c_hr, c_ra;
    n_ex = 0; c_halt = 0; c_run = 0; c_un = 0; c_hr = 0; c_ra = 0;
    for (int h = 0; h < NH; h++) begin
      if (member[h]) begin
        n_ex++;
        if (h_inreset[h]) c_un++;
        else if (h_halted[h] != (fault == 6'd16)) c_halt++;
        else c_run++;
        if (havereset[h]) c_hr++;
        if (h_resumeack[h]) c_ra++;
      end
    end
    n_mem = n_ex + (ne_member ? 1 : 0);
    dmstatus = 32'd0;
    dmstatus[19] = n_ex > 0 && c_hr == n_ex;
    dmstatus[18] = c_hr > 0;
    dmstatus[17] = n_ex > 0 && c_ra == n_ex;
    dmstatus[16] = c_ra > 0;
    dmstatus[15] = n_mem > 0 && ne_member && n_ex == 0;
    dmstatus[14] = ne_member;
    dmstatus[13] = n_mem > 0 && c_un == n_mem;
    dmstatus[12] = c_un > 0;
    dmstatus[11] = n_mem > 0 && c_run == n_mem;
    dmstatus[10] = c_run > 0;
    dmstatus[9] = n_mem > 0 && c_halt == n_mem;
    dmstatus[8] = c_halt > 0;
    dmstatus[22] = (PBS == 1) && (fault != 6'd40);
    dmstatus[7] = authenticated;
    dmstatus[6] = auth_cnt != 3'd0;
    dmstatus[5] = 1'b1;
    dmstatus[3:0] = (fault == 6'd14) ? 4'd0 : 4'd2;
    if (fault == 6'd37) dmstatus[21] = 1'b1;
    if (fault == 6'd38) dmstatus[8] = 1'b0;
    if (fault == 6'd39) dmstatus[17:16] = 2'b00;
    if (!authenticated) dmstatus = dmstatus & 32'hcf;
  end

  // ------------------------------------------------------------------------------------------------------- register read
  logic [31:0] haltsum0;
  always_comb begin
    haltsum0 = 32'd0;
    if (hartsel[19:5] == 15'd0) for (int h = 0; h < NH; h++) haltsum0[h] = h_halted[h];
    if (fault == 6'd13) haltsum0 = ~haltsum0;
  end
  logic [31:0] sbcs;
  assign sbcs = {(fault == 6'd34) ? 3'd5 : 3'd1, 6'd0, sbbusyerror, sb_busy, sb_readonaddr, sb_access, sb_autoinc, sb_readondata, sberror, 7'd32, 5'b00111};
  logic [31:0] abstractcs;
  assign abstractcs = {3'd0, 5'(PBS), 11'd0, ex_busy, 1'b0, cmderr, 4'd0, (fault == 6'd15) ? 4'd13 : 4'd2};

  always_comb begin
    dmi_rdata = 32'd0;
    case (dmi_addr)
      A_DATA0: dmi_rdata = data0;
      A_DATA1: dmi_rdata = data1;
      A_DMCONTROL: begin
        dmi_rdata[29] = hartreset_q;
        dmi_rdata[26] = hasel;
        dmi_rdata[25:16] = hartsel[9:0] | ((fault == 6'd42) ? 10'h4 : 10'h0);
        dmi_rdata[15:6] = hartsel[19:10];
        dmi_rdata[1] = ndmreset_q;
        dmi_rdata[0] = dmactive;
        if (fault == 6'd20 && hartsel < NH) dmi_rdata[31] = haltreq[hartsel[0]];
      end
      A_DMSTATUS: dmi_rdata = dmstatus;
      A_HAWINDOWSEL: dmi_rdata = 32'd0;
      A_HAWINDOW: dmi_rdata = {{(32-NH){1'b0}}, hamask} | ((fault == 6'd43) ? 32'h8000_0000 : 32'd0);
      A_ABSTRACTCS: dmi_rdata = abstractcs;
      A_ABSTRACTAUTO: dmi_rdata = aauto;
      A_SBCS: dmi_rdata = sbcs;
      A_SBADDRESS0: dmi_rdata = sbaddr;
      A_SBDATA0: dmi_rdata = sbdata0;
      A_HALTSUM0: dmi_rdata = haltsum0;
      7'h7f: dmi_rdata = (fault == 6'd21) ? 32'hdead : 32'd0;
      default: begin
        dmi_rdata = 32'd0;
        if (dmi_addr[6:4] == 3'b010 && 32'(dmi_addr[3:0]) < 32'(PBS)) dmi_rdata = progbuf[dmi_addr[3:0]];
      end
    endcase
    // a locked DM reads 0 except dmstatus (version, authenticated, authbusy), dmcontrol.dmactive and authdata (spec 3.11)
    if (!authenticated) begin
      case (dmi_addr)
        A_DMSTATUS: ;
        A_DMCONTROL: dmi_rdata = {31'd0, dmactive};
        A_DATA0: dmi_rdata = (fault == 6'd41) ? (data0 | 32'ha5a5) : 32'd0;
        default: dmi_rdata = 32'd0;
      endcase
    end
  end

  // --------------------------------------------------------------------------------------------- command start decision
  // the command a write to `command` or an autoexec access would start, and its validation (spec 3.6)
  wire is_cmd_wr = dmi_valid && dmi_write && dmi_addr == A_COMMAND;
  wire pb_hit = dmi_addr[6:4] == 3'b010 && 32'(dmi_addr[3:0]) < 32'(PBS);
  wire is_auto = dmi_valid && ((dmi_addr == A_DATA0 && aauto[0] && fault != 6'd33) || (dmi_addr == A_DATA1 && aauto[1]) ||
                               (pb_hit && aauto[16 + int'(dmi_addr[3:0])]));
  wire [31:0] cmd_w = is_cmd_wr ? dmi_wdata : last_cmd;
  wire [7:0] ctype = cmd_w[31:24];
  wire [2:0] c_size = cmd_w[22:20];
  wire c_transfer = cmd_w[17];
  wire [15:0] c_regno = cmd_w[15:0];
  wire [31:0] sel_state_ok_h = {31'd0, (hartsel < NH) && !h_inreset[hartsel[0]] && h_halted[hartsel[0]]};
  logic [2:0] cmd_err;
  always_comb begin
    cmd_err = 3'd0;
    case (ctype)
      8'd0: begin
        if (cmd_w[23] || cmd_w[18]) cmd_err = 3'd2;
        else if (c_transfer && c_size != 3'd2 && !(fault == 6'd30 && c_size == 3'd5)) cmd_err = 3'd2;
        else if (!sel_state_ok_h[0]) cmd_err = 3'd4;
        else if (fault != 6'd31 && c_transfer && !(c_regno >= 16'h1000 && c_regno <= 16'h101f) && !acc_ok_h[hartsel[0]]) cmd_err = 3'd3;
      end
      8'd2: begin
        if (cmd_w[23] || c_size > 3'd2) cmd_err = 3'd2;
        else if (!sel_state_ok_h[0]) cmd_err = 3'd4;
      end
      8'd7: cmd_err = (fault == 6'd8) ? 3'd0 : 3'd2;
      default: cmd_err = 3'd2;
    endcase
  end

  // abstract register access port of the selected hart (the command engine drives it when it executes)
  wire ex_exec = ex_busy && ex_wait == 0 && ex_cmd[31:24] == 8'd0 && ex_cmd[17];
  assign acc_write = ex_cmd[16];
  assign acc_wdata = data0;
  assign acc_regno = ex_busy ? ex_cmd[15:0] : c_regno;
  always_comb begin
    for (int h = 0; h < NH; h++) acc_valid_h[h] = ex_exec && (ex_hart == h);
  end
  wire [31:0] acc_rdata_sel = acc_rdata_h[ex_hart[0]];

  // ------------------------------------------------------------------------------------------------------------ RAM helpers
  function automatic logic ram_ok(input logic [31:0] a);
    ram_ok = (a[31:14] == RAM_BASE[31:14]);
  endfunction
  function automatic logic [31:0] ram_read(input logic [31:0] a, input logic [2:0] sz);
    logic [31:0] w;
    w = ram[a[13:2]] >> (8 * a[1:0]);
    case (sz)
      3'd0: ram_read = {24'd0, w[7:0]};
      3'd1: ram_read = {16'd0, w[15:0]};
      default: ram_read = w;
    endcase
  endfunction

  // ------------------------------------------------------------------------------------------------------------ main
  logic [NH-1:0] sel_n;
  logic [19:0] hartsel_n;
  logic hasel_n;
  logic [31:0] ram_w;
  logic [2:0] sz;
  logic [31:0] a;
  logic inc_ok;

  always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      dmactive <= 1'b0; hasel <= 1'b0; hartreset_q <= 1'b0; ndmreset_q <= 1'b0; hartsel <= 20'd0;
      hamask <= '0; haltreq <= '0; rhr <= '0; hartreset_set <= '0; resume_pulse <= '0; havereset <= '0;
      data0 <= 32'd0; data1 <= 32'd0; last_cmd <= 32'd0; aauto <= 32'd0; cmderr <= 3'd0; ex_busy <= 1'b0; ex_cmd <= 32'd0;
      for (int i = 0; i < 16; i++) progbuf[i] <= 32'd0;
      authenticated <= (AUTH_KEY == 32'd0); auth_pending <= 1'b0; auth_cnt <= 3'd0;
      ex_wait <= 0; ex_hart <= 0; cmd_starts <= 32'd0;
      sb_readonaddr <= 1'b0; sb_autoinc <= 1'b0; sb_readondata <= 1'b0; sbbusyerror <= 1'b0; sb_busy <= 1'b0; sb_wr <= 1'b0; sb_inc <= 1'b0;
      sb_access <= 3'd2; sberror <= 3'd0; sbaddr <= 32'd0; sbdata0 <= 32'd0; sb_accesses <= 32'd0; sb_wait <= 0;
      sb_ev <= 1'b0; sb_ev_write <= 1'b0; sb_ev_ok <= 1'b0; sb_ev_addr <= 32'd0; sb_ev_data <= 32'd0; sb_ev_size <= 4'd0;
      for (int i = 0; i < 4096; i++) ram[i] <= 32'd0;
    end else begin
      resume_pulse <= '0;
      sb_ev <= 1'b0;
      // ---------------------------------------------------------------------------------------------- DMI access
      if (dmi_valid) begin
        if (dmi_addr == A_DMCONTROL && dmi_write) begin
          if (!dmi_wdata[0]) begin
            dmactive <= 1'b0; hasel <= 1'b0; hartsel <= 20'd0; hamask <= '0; haltreq <= '0; rhr <= '0;
            hartreset_q <= 1'b0; ndmreset_q <= 1'b0; aauto <= 32'd0; last_cmd <= 32'd0; ex_busy <= 1'b0;
            if (fault != 6'd27) begin data0 <= 32'd0; data1 <= 32'd0; cmderr <= 3'd0; end
            for (int i = 0; i < 16; i++) progbuf[i] <= 32'd0;
            authenticated <= (AUTH_KEY == 32'd0); auth_pending <= 1'b0; auth_cnt <= 3'd0;
            sb_readonaddr <= 1'b0; sb_autoinc <= 1'b0; sb_readondata <= 1'b0; sb_access <= 3'd2; sberror <= 3'd0; sbbusyerror <= 1'b0;
            sbaddr <= 32'd0; sbdata0 <= 32'd0; sb_busy <= 1'b0;
          end else if (!authenticated) begin
            dmactive <= 1'b1;   // a locked DM only implements dmactive
          end else begin
            dmactive <= 1'b1;
            hartsel_n = ({10'd0, dmi_wdata[15:6]} << 10 | {10'd0, dmi_wdata[25:16]}) & ((20'd1 << HSL) - 20'd1);
            hasel_n = dmi_wdata[26];
            hartsel <= hartsel_n;
            hasel <= hasel_n;
            for (int h = 0; h < NH; h++) sel_n[h] = (hartsel_n == h) || (hasel_n && hamask[h]);
            for (int h = 0; h < NH; h++) begin
              if (sel_n[h]) begin
                haltreq[h] <= dmi_wdata[31];
                if (dmi_wdata[28] && fault != 6'd19) havereset[h] <= 1'b0;
                if (dmi_wdata[2]) rhr[h] <= 1'b0;
                else if (dmi_wdata[3]) rhr[h] <= 1'b1;
              end
            end
            if (dmi_wdata[30] && (!dmi_wdata[31] || fault == 6'd2) && fault != 6'd24) resume_pulse <= sel_n;
            if (dmi_wdata[29] && !hartreset_q) begin
              hartreset_set <= sel_n;
              if (fault != 6'd12) havereset <= havereset | sel_n;
            end
            hartreset_q <= dmi_wdata[29];
            if (dmi_wdata[1] && !ndmreset_q && fault != 6'd12) havereset <= '1;
            ndmreset_q <= dmi_wdata[1];
          end
        end else if (dmi_write && dmi_addr == A_AUTHDATA) begin
          // authentication: a write of the key unlocks the DM after 4 clocks (authbusy meanwhile); a wrong key leaves it locked
          if (auth_cnt == 3'd0 && AUTH_KEY != 32'd0) begin auth_cnt <= 3'd4; auth_pending <= (dmi_wdata == AUTH_KEY); end
        end else if (dmactive && authenticated) begin
          if (dmi_write) begin
            case (dmi_addr)
              A_DATA0: begin
                if (ex_busy) begin if (cmderr == 0 && fault != 6'd29) cmderr <= 3'd1; end
                else if (fault != 6'd9) data0 <= dmi_wdata;
              end
              A_DATA1: begin
                if (ex_busy) begin if (cmderr == 0) cmderr <= 3'd1; end
                else data1 <= dmi_wdata;
              end
              A_HAWINDOW: hamask <= dmi_wdata[NH-1:0];
              A_ABSTRACTCS: begin
                if (ex_busy) begin if (cmderr == 0) cmderr <= 3'd1; end
                else cmderr <= cmderr & ~dmi_wdata[10:8];
              end
              A_ABSTRACTAUTO: begin
                if (ex_busy) begin if (cmderr == 0) cmderr <= 3'd1; end
                else aauto <= dmi_wdata & AA_MASK;
              end
              A_SBCS: if (!sb_busy) begin
                sb_readonaddr <= dmi_wdata[20]; sb_access <= dmi_wdata[19:17]; sb_autoinc <= dmi_wdata[16]; sb_readondata <= dmi_wdata[15];
                if (dmi_wdata[22]) sbbusyerror <= 1'b0;
                sberror <= sberror & ~dmi_wdata[14:12];
              end
              A_SBADDRESS0: begin
                if (sb_busy) begin if (fault != 6'd35) sbbusyerror <= 1'b1; end
                else begin
                  sbaddr <= dmi_wdata;
                  if (sberror == 0 && !sbbusyerror && sb_readonaddr && fault != 6'd17) begin
                    if (sb_access > 3'd2 && !(fault == 6'd10 && sb_access == 3'd4)) sberror <= 3'd4;
                    else begin sb_busy <= 1'b1; sb_wr <= 1'b0; sb_inc <= sb_autoinc; sb_wait <= SB_LAT; end
                  end
                end
              end
              A_SBDATA0: begin
                if (sb_busy) begin if (fault != 6'd35) sbbusyerror <= 1'b1; end
                else if ((sberror == 0 && !sbbusyerror) || fault == 6'd36) begin
                  sbdata0 <= dmi_wdata;
                  if (sb_access > 3'd2 && !(fault == 6'd10 && sb_access == 3'd4)) sberror <= 3'd4;
                  else begin sb_busy <= 1'b1; sb_wr <= 1'b1; sb_inc <= sb_autoinc; sb_wait <= SB_LAT; end
                end
              end
              default: ;
            endcase
            // program buffer words (registers): busy error while a command executes, otherwise stored when implemented
            if (dmi_addr[6:4] == 3'b010) begin
              if (ex_busy) begin if (cmderr == 0) cmderr <= 3'd1; end
              else if (32'(dmi_addr[3:0]) < 32'(PBS)) progbuf[dmi_addr[3:0]] <= dmi_wdata;
            end
          end else begin
            case (dmi_addr)
              A_DATA0, A_DATA1: if (ex_busy && cmderr == 0) cmderr <= 3'd1;
              A_SBCS: if (fault == 6'd18) sberror <= 3'd0;
              A_SBDATA0: begin
                if (sb_busy) sbbusyerror <= 1'b1;
                else if (sberror == 0 && !sbbusyerror && sb_readondata && fault != 6'd26) begin
                  if (sb_access > 3'd2 && !(fault == 6'd10 && sb_access == 3'd4)) sberror <= 3'd4;
                  else begin sb_busy <= 1'b1; sb_wr <= 1'b0; sb_inc <= sb_autoinc; sb_wait <= SB_LAT; end
                end
              end
              default: ;
            endcase
          end
          // command start (a write to command, or an access to a data register whose abstractauto bit is set)
          if (is_cmd_wr || (is_auto && !ex_busy)) begin
            if (ex_busy) begin
              if (cmderr == 0) cmderr <= 3'd1;
            end else if (cmderr != 0 && fault != 6'd7 && !(fault == 6'd28 && cmd_err != 0)) begin
              // ignored while cmderr is set
            end else begin
              last_cmd <= cmd_w;
              if (cmd_err != 0) cmderr <= cmd_err;
              else begin
                cmd_starts <= cmd_starts + 32'd1;
                ex_busy <= 1'b1; ex_cmd <= cmd_w; ex_wait <= CMD_LAT; ex_hart <= int'(hartsel);
              end
            end
          end
        end
      end
      // ----------------------------------------------------------------------------------------- command engine
      if (ex_busy) begin
        if (ex_wait > 0) ex_wait <= ex_wait - 1;
        else if (fault == 6'd32) begin
          // stuck: the command never completes
        end else begin
          ex_busy <= 1'b0;
          case (ex_cmd[31:24])
            8'd0: begin
              if (ex_cmd[17] && !ex_cmd[16]) data0 <= acc_rdata_sel;
              if (ex_cmd[19]) last_cmd <= {last_cmd[31:16], last_cmd[15:0] + 16'd1};
            end
            8'd2: begin
              sz = ex_cmd[22:20];
              a = data1;
              if ((a & ((32'd1 << sz) - 32'd1)) != 0 || !ram_ok(a)) begin
                if (cmderr == 0) cmderr <= 3'd5;
              end else begin
                if (ex_cmd[16]) begin
                  ram_w = ram[a[13:2]];
                  case (sz)
                    3'd0: ram_w = (ram_w & ~(32'hff << (8 * a[1:0]))) | ((data0 & 32'hff) << (8 * a[1:0]));
                    3'd1: ram_w = (ram_w & ~(32'hffff << (8 * a[1:0]))) | ((data0 & 32'hffff) << (8 * a[1:0]));
                    default: ram_w = data0;
                  endcase
                  ram[a[13:2]] <= ram_w;
                end else data0 <= ram_read(a, sz);
                if (ex_cmd[19]) data1 <= a + (32'd1 << sz);
              end
            end
            default: ;
          endcase
        end
      end
      if (auth_cnt != 3'd0) begin
        auth_cnt <= auth_cnt - 3'd1;
        if (auth_cnt == 3'd1 && auth_pending) begin authenticated <= 1'b1; auth_pending <= 1'b0; end
      end
      // ------------------------------------------------------------------------------------ system bus engine
      if (sb_busy) begin
        if (sb_wait > 1) sb_wait <= sb_wait - 1;
        else begin
          sb_busy <= 1'b0;
          sz = (sb_access > 3'd2) ? 3'd2 : sb_access;
          a = (sb_wr && fault == 6'd25) ? sbaddr + 32'd4 : sbaddr;
          inc_ok = 1'b1;
          sb_ev <= 1'b1; sb_ev_write <= sb_wr; sb_ev_addr <= a; sb_ev_size <= 4'd1 << sb_access;
          sb_accesses <= sb_accesses + 32'd1;
          if ((a & ((32'd1 << sz) - 32'd1)) != 0) begin
            sberror <= 3'd3; inc_ok = 1'b0; sb_ev_ok <= 1'b0; sb_ev_data <= sbdata0;
          end else if (!ram_ok(a)) begin
            sberror <= 3'd2; inc_ok = 1'b0; sb_ev_ok <= 1'b0; sb_ev_data <= sbdata0;
          end else begin
            sb_ev_ok <= 1'b1;
            if (sb_wr) begin
              ram_w = ram[a[13:2]];
              case (sz)
                3'd0: ram_w = (ram_w & ~(32'hff << (8 * a[1:0]))) | ((sbdata0 & 32'hff) << (8 * a[1:0]));
                3'd1: ram_w = (ram_w & ~(32'hffff << (8 * a[1:0]))) | ((sbdata0 & 32'hffff) << (8 * a[1:0]));
                default: ram_w = sbdata0;
              endcase
              ram[a[13:2]] <= ram_w;
              sb_ev_data <= sbdata0;
            end else begin
              sbdata0 <= ram_read(a, sz);
              sb_ev_data <= ram_read(a, sz);
            end
          end
          if (inc_ok && sb_inc && fault != 6'd11) sbaddr <= sbaddr + (32'd1 << sb_access);
        end
      end
    end
  end

  // ------------------------------------------------------------------------------------------------------------ probe
  assign p_cmd_busy = ex_busy;
  assign p_cmd_starts = cmd_starts;
  assign p_sb_busy = sb_busy;
  assign p_sb_accesses = sb_accesses;
  assign p_cmderr = cmderr;
  assign p_sberror = sberror;
  assign p_sbbusyerror = sbbusyerror;
  assign p_sbaddr = sbaddr;
  assign p_halted = h_halted;
  assign p_resumeack = h_resumeack;
  assign p_havereset = havereset;
  assign p_available = ~h_inreset;
  assign p_hartsel = hartsel;
  assign p_hasel = hasel;
  assign p_hamask = hamask;
  assign p_dmactive = dmactive;
  assign p_authenticated = authenticated;
endmodule
