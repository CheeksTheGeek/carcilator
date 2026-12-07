// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// LPDDR2-N (NVM) part of the E2E-LPDDR2 controller (included inside module lpddr2_ref_ctrl): PREACT / ACT / READ / WRITE through the row
// buffers, the overlay window (JESD209-2F 4: query string, status register, block unlock / erase / word and buffered program /
// suspend / resume / lock) and the array read back with the overlay disabled. Written from JESD209-2F 4 and 5.1.2 / 5.8.

  localparam int BYTES_PER_BURST = 4 * BYTES;           // BL4
  localparam int RDB = P_NVM ? P_RDB_BYTES : 32;
  logic [7:0] nv_exp [0:63];
  logic [7:0] nv_msk [0:63];
  logic [7:0] nv_wd  [0:63];
  int nb_next = 0;

  function automatic int nvm_bank();
    nb_next = (nb_next + 1) % NB;
    return nb_next;
  endfunction

  // the earliest ACT of row buffer b: tRP after its Preactive, tRC after its last Activate, tRRD after the Activate of another row buffer,
  // read / write to Activate of the same row buffer (RD_ACT, tWRA)
  function automatic int e_act_nvm_t(input int b);
    int e;
    e = mx(g_cmd_ok, b_preact_c[b] + P_TRP_NVM);
    e = mx(e, b_act_c[b] + v_trc_n);
    e = mx(e, b_rdy[b]);
    for (int k = 0; k < NB; k++) if (k != b) e = mx(e, b_act_c[k] + v_trrd_n);
    return e;
  endfunction

  task automatic nvm_open(input int b, input longint addr);
    int upper, lower;
    upper = int'((addr >> 20) & 64'h1fff);
    lower = int'((addr >> 5) & 64'h7fff);
    at(mx(g_cmd_ok, b_pre_ok[b]));
    x_preact(b, upper);
    at(e_act_nvm_t(b));
    x_act_nvm(b, lower);
    b_nvaddr[b] = addr & ~(longint'(RDB) - 1);
  endtask

  // bytes nv_exp[0..n-1] (masked by nv_msk) at address addr read through row buffer b: one BL4 burst
  task automatic nvm_read(input int b, input longint addr, input int n);
    int idx0, base_i, col, byte_i;
    nvm_open(b, addr);
    base_i = int'(addr & (longint'(RDB) - 1)) & ~(BYTES_PER_BURST - 1);
    idx0 = int'(addr & (longint'(RDB) - 1)) - base_i;
    col = base_i / BYTES;
    ignore_buf();
    for (int i = 0; i < n; i++) begin
      byte_i = idx0 + i;
      exp_buf[byte_i / BYTES][8 * (byte_i % BYTES) +: 8] = nv_exp[i];
      msk_buf[byte_i / BYTES][8 * (byte_i % BYTES) +: 8] = nv_msk[i];
    end
    at(e_col(0, b));
    x_rd(b, col, 0, 4, 4);
  endtask

  // bytes nv_wd[0..n-1] written to address addr through row buffer b (all other bytes of the burst masked by DM)
  task automatic nvm_write(input int b, input longint addr, input int n);
    int idx0, base_i, col, byte_i;
    nvm_open(b, addr);
    base_i = int'(addr & (longint'(RDB) - 1)) & ~(BYTES_PER_BURST - 1);
    idx0 = int'(addr & (longint'(RDB) - 1)) - base_i;
    col = base_i / BYTES;
    for (int j = 0; j < 16; j++) begin wd_buf[j] = 0; wm_buf[j] = '1; end
    for (int i = 0; i < n; i++) begin
      byte_i = idx0 + i;
      wd_buf[byte_i / BYTES][8 * (byte_i % BYTES) +: 8] = nv_wd[i];
      wm_buf[byte_i / BYTES][byte_i % BYTES] = 1'b0;
    end
    at(e_col(1, b));
    x_wr(b, col, 0, 4, 4);
  endtask

  // overlay window (OWBA = 0 after reset: the window covers the array addresses 0 .. 8191)
  task automatic ow_w(input int off, input longint val, input int n);
    for (int i = 0; i < n; i++) nv_wd[i] = val[8 * i +: 8];
    nvm_write(nvm_bank(), longint'(off), n);
  endtask
  task automatic ow_cmd(input int code, input longint addr, input longint data, input longint multi);
    ow_w('h80, code, 2);
    ow_w('h88, addr, 4);
    ow_w('h84, data, 4);
    ow_w('h90, multi, 4);
    ow_w('hc0, 1, 2);
  endtask
  // status register (offset 0xCC, 16 bit): bit 7 (DRB) = ready; `full` also compares the other bits
  task automatic ow_status(input bit ready, input bit full);
    for (int i = 0; i < 16; i++) begin nv_exp[i] = 0; nv_msk[i] = 0; end
    nv_exp[0] = ready ? 8'h80 : 8'h00;
    nv_msk[0] = full ? 8'hff : 8'h80;
    nv_exp[1] = 8'h00;
    nv_msk[1] = full ? 8'hff : 8'h00;
    nvm_read(nvm_bank(), 64'hcc, 2);
  endtask
  task automatic wait_ps(input longint ps);
    idle(cdiv(ps, tck) + 4);
  endtask

  task automatic nvm_read_words(input longint addr, input int n, input logic [15:0] w0, input logic [15:0] w1, input logic [15:0] w2, input logic [15:0] w3);
    for (int i = 0; i < 64; i++) begin nv_exp[i] = 0; nv_msk[i] = 0; end
    nv_exp[0] = w0[7:0]; nv_exp[1] = w0[15:8]; nv_exp[2] = w1[7:0]; nv_exp[3] = w1[15:8];
    nv_exp[4] = w2[7:0]; nv_exp[5] = w2[15:8]; nv_exp[6] = w3[7:0]; nv_exp[7] = w3[15:8];
    for (int i = 0; i < n; i++) nv_msk[i] = 8'hff;
    nvm_read(nvm_bank(), addr, n);
  endtask

  task automatic nvm_tests();
    logic [7:0] v;
    bit u;
    longint a1, a2;
    a1 = 64'h20000;           // block 1 (the default block is 128 KiB): outside the overlay window
    a2 = 64'h40000;           // block 2
    // MR20 (row data buffer geometry) and MR21 (tRCD) as the datasheet values say (3.5.1 MR20 / MR21)
    mrr(20, v, u);
    chk(!u && v[2:0] === 3'(($clog2(RDB)) - 5) && v[3] === P_RB8, $sformatf("MR20 = %02h expected RDB %0d B, RB8 %0d", v, RDB, P_RB8));
    mrr(21, v, u);
    chk(!u && ((int'(v[7:4]) * 16 + int'(v[3:0])) == P_NVM_TRCD_PS / 1000), $sformatf("MR21 = %02h expected tRCDMIN %0d ns", v, P_NVM_TRCD_PS / 1000));
    // the overlay window on
    c_mrw(24, 1);
    // query string "PFOW" (4.1), status register ready
    nvm_read_words(64'h0, 8, 16'h0050, 16'h0046, 16'h004f, 16'h0057);
    ow_status(1, 1);
    // block unlock, then erase of block 1 (busy while it runs)
    ow_cmd('h62, a1, 0, a1);
    wait_ps(P_NVM_T_LOCK_PS);
    ow_status(1, 1);
    ow_cmd('h20, a1, 0, 0);
    ow_status(0, 0);
    wait_ps(P_NVM_T_ERASE_PS);
    ow_status(1, 1);
    // word program, then buffered program
    ow_cmd('h41, a1 + 64'h40, 64'ha55a, 0);
    wait_ps(P_NVM_T_PROG_WORD_PS);
    ow_status(1, 1);
    for (int i = 0; i < 8; i++) nv_wd[i] = 8'h11 * (i + 1);
    nvm_write(nvm_bank(), 64'h100, 8);                       // program buffer (offset 0x100 .. 0x13f)
    ow_cmd('he9, a1 + 64'h80, 0, 8);
    wait_ps(P_NVM_T_PROG_BUF_PS);
    ow_status(1, 1);
    // a locked block rejects a program (block 2 was never unlocked): the status register reports the error, cleared by writing the bits
    ow_cmd('h41, a2, 64'h1234, 0);
    wait_ps(P_NVM_T_PROG_WORD_PS);
    ow_status(1, 0);
    ow_w('hcc, 64'h0092, 2);
    ow_status(1, 1);
    // erase suspend and resume (4.1.1.6): block 2 unlocked, erase started, suspended, resumed
    ow_cmd('h62, a2, 0, a2);
    wait_ps(P_NVM_T_LOCK_PS);
    ow_cmd('h20, a2, 0, 0);
    ow_w('hc8, 1, 2);
    ow_status(1, 0);
    ow_cmd('hd0, 0, 0, 0);
    wait_ps(P_NVM_T_ERASE_PS);
    ow_status(1, 1);
    // overlay window off: the array reads back what was programmed
    c_mrw(24, 2);
    nvm_read_words(a1 + 64'h40, 8, 16'ha55a, 16'hffff, 16'hffff, 16'hffff);
    nvm_read_words(a1 + 64'h80, 8, 16'h2211, 16'h4433, 16'h6655, 16'h8877);
    nvm_read_words(a1 + 64'h00, 8, 16'hffff, 16'hffff, 16'hffff, 16'hffff);
    nvm_read_words(a2 + 64'h00, 8, 16'hffff, 16'hffff, 16'hffff, 16'hffff);
    // random reads of erased flash through all row buffers
    for (int k = 0; k < ntxn / 4; k++) begin
      longint ra;
      ra = a1 + longint'((rnd() % 2048) * 8) + 64'h400;
      nvm_read_words(ra, 8, 16'hffff, 16'hffff, 16'hffff, 16'hffff);
      if ((rnd() % 7) == 0) idle(rnd() % 9);
    end
    quiesce_nvm();
  endtask

  task automatic quiesce_nvm();
    int e;
    e = mx(g_cmd_ok, data_quiet());
    at(e);
  endtask
