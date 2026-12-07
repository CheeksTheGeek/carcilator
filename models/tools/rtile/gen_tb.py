#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate a top-level testbench: the generated R-tile shell + a reference application per port connected by port name (the per-segment ports of the shell
are concatenated into the application's buses).

Usage: gen_tb.py <config.json> <out.sv> [--limit-ns N] [--no-flr-done] [--x-tx-valid-ns N] [--app ref|sr]
The reference application is rtl/rtile_ref (one function) or, for an SR-IOV / multi-PF configuration, an x4 port or a bifurcated IP (2x8, 4x4: one application
instance per port), rtl/rtile_ref_sr (function-aware); --app forces one for a single-port IP. Every shell port the applications do not use is tied 0 (inputs; the
cold / warm PERST inputs 1) or left open (outputs); pin_perst_n is released after 100 ns and ninit_done is 0. A simulated-time limit (--limit-ns, default 4 ms)
prints `PCIE4: FAIL (testbench time limit ...)` and stops with $fatal (not armed with +PCIE4_VFIO_SOCK=). --no-flr-done: the application's flr_completed_pf is
left open (the shell's FLR guard test). --x-tx-valid-ns N: from N ns the application's tx_st0_hvalid_i is X (an RT-FR-08 negative; single-port IP).
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import gen_shell  # noqa: E402
import ports as P  # noqa: E402

# application port -> shell port of Port 0
SIMPLE = {
    'clk': 'coreclkout_hip', 'reset_status_n': 'p0_reset_status_n_o', 'link_up': 'p0_link_up_o', 'rx_st_ready': 'p0_rx_st_ready_i', 'tx_st_ready': 'p0_tx_st_ready_o',
    'rx_hcrdt_update': 'p0_rx_st_hcrdt_update_i', 'rx_hcrdt_cnt': 'p0_rx_st_hcrdt_update_cnt_i', 'rx_hcrdt_init': 'p0_rx_st_hcrdt_init_i',
    'rx_hcrdt_init_ack': 'p0_rx_st_hcrdt_init_ack_o', 'rx_dcrdt_update': 'p0_rx_st_dcrdt_update_i', 'rx_dcrdt_cnt': 'p0_rx_st_dcrdt_update_cnt_i',
    'rx_dcrdt_init': 'p0_rx_st_dcrdt_init_i', 'rx_dcrdt_init_ack': 'p0_rx_st_dcrdt_init_ack_o',
    'tx_hcrdt_update': 'p0_tx_st_hcrdt_update_o', 'tx_hcrdt_cnt': 'p0_tx_st_hcrdt_update_cnt_o', 'tx_hcrdt_init': 'p0_tx_st_hcrdt_init_o',
    'tx_hcrdt_init_ack': 'p0_tx_st_hcrdt_init_ack_i', 'tx_dcrdt_update': 'p0_tx_st_dcrdt_update_o', 'tx_dcrdt_cnt': 'p0_tx_st_dcrdt_update_cnt_o',
    'tx_dcrdt_init': 'p0_tx_st_dcrdt_init_o', 'tx_dcrdt_init_ack': 'p0_tx_st_dcrdt_init_ack_i',
    'hip_address': 'p0_hip_reconfig_address_i', 'hip_read': 'p0_hip_reconfig_read_i', 'hip_readdata': 'p0_hip_reconfig_readdata_o',
    'hip_readdatavalid': 'p0_hip_reconfig_readdatavalid_o', 'hip_waitrequest': 'p0_hip_reconfig_waitrequest_o',
    'app_int': 'p0_app_int_i', 'app_int_ready': 'p0_app_int_ready_o', 'flr_rcvd_pf': 'p0_flr_rcvd_pf_o', 'flr_completed_pf': 'p0_flr_completed_pf_i',
}
# the function-aware application: more ports
SIMPLE_SR = {
    'flr_rcvd_vf': 'p0_flr_rcvd_vf_o', 'flr_rcvd_pf_num': 'p0_flr_rcvd_pf_num_o', 'flr_rcvd_vf_num': 'p0_flr_rcvd_vf_num_o',
    'flr_completed_vf': 'p0_flr_completed_vf_i', 'flr_completed_pf_num': 'p0_flr_completed_pf_num_i', 'flr_completed_vf_num': 'p0_flr_completed_vf_num_i',
    'cii_req': 'p0_cii_req_o', 'cii_hdr_first_be': 'p0_cii_hdr_first_be_o', 'cii_func_num': 'p0_cii_func_num_o',
    'cii_wr_vf_active': 'p0_cii_wr_vf_active_o', 'cii_vf_num': 'p0_cii_vf_num_o', 'cii_wr': 'p0_cii_wr_o', 'cii_addr': 'p0_cii_addr_o',
    'cii_dout': 'p0_cii_dout_o', 'cii_override_en': 'p0_cii_override_en_i', 'cii_override_din': 'p0_cii_override_din_i', 'cii_halt': 'p0_cii_halt_i',
}
# the Root Port application (rtl/rtile_rp_ref, Port Mode = Root Port): the ports of an endpoint application minus the EP-only ones, plus the Hard IP reconfiguration write side
SIMPLE_RP = {k: v for k, v in SIMPLE.items() if k not in ('app_int', 'app_int_ready', 'flr_rcvd_pf', 'flr_completed_pf')}
SIMPLE_RP.update({'pm_turnoff': 'p0_apps_pm_xmt_turnoff_i', 'init_rst': 'p0_app_init_rst_i', 'hip_write': 'p0_hip_reconfig_write_i', 'hip_writedata': 'p0_hip_reconfig_writedata_i', 'irq_status': 'p0_irq_status_o',
                  'sys_atten': 'p0_sys_atten_button_pressed_i', 'sys_pwrfault': 'p0_sys_pwr_fault_det_i', 'sys_cmdcpl': 'p0_sys_cmd_cpled_int_i',
                  'sys_predet': 'p0_sys_pre_det_state_i', 'sys_mrl': 'p0_sys_mrl_sensor_state_i', 'sys_emi': 'p0_sys_eml_interlock_engaged_i'})
# application ports that are inputs of the application and may be missing in the shell (tied then); an output port that is missing is left open
SR_IN = {'irq_status': 1, 'cii_req': 1, 'cii_hdr_first_be': 4, 'cii_func_num': 3, 'cii_wr_vf_active': 1, 'cii_vf_num': 11, 'cii_wr': 1, 'cii_addr': 10, 'cii_dout': 32}
# app bus -> (shell port suffix, per-segment width, shell port suffix on the other side); `w` is replaced by the class's data width
RX = {'rx_st_data': ('data', 'D'), 'rx_st_hdr': ('hdr', 128), 'rx_st_prefix': ('prefix', 32), 'rx_st_sop': ('sop', 1), 'rx_st_eop': ('eop', 1),
      'rx_st_dvalid': ('dvalid', 1), 'rx_st_hvalid': ('hvalid', 1), 'rx_st_pvalid': ('pvalid', 1), 'rx_st_empty': ('empty', 'E'), 'rx_st_bar': ('bar', 3)}
RX_SR = {'rx_st_pfnum': ('pfnum', 3), 'rx_st_vfnum': ('vfnum', 11), 'rx_st_vfactive': ('vfactive', 1)}
TX = {'tx_st_data': ('data', 'D'), 'tx_st_hdr': ('hdr', 128), 'tx_st_tlp_prfx': ('prefix', 32), 'tx_st_sop': ('sop', 1), 'tx_st_eop': ('eop', 1),
      'tx_st_dvalid': ('dvalid', 1), 'tx_st_hvalid': ('hvalid', 1), 'tx_st_pvalid': ('pvalid', 1)}



def sparse_vfs(cfg):
    """`app_sparse_vfs` of the configuration (not an IP parameter: a knob of the reference application): the VFs the function-aware application implements when
    the device has more VFs than it can give a RAM each (2048 VFs), "pf:vf,pf:vf,..." at most 16; returned as the SPARSE / S0..S15 parameter text."""
    s = str(cfg.get('app_sparse_vfs', '')).strip()
    if not s:
        return ''
    ids = [tuple(int(x, 0) for x in t.split(':')) for t in s.split(',')]
    if len(ids) > 16 or any(not (0 <= pf < 8 and 0 <= vf < 2048) for pf, vf in ids):
        raise SystemExit('gen_tb: app_sparse_vfs: at most 16 "pf:vf" pairs (pf 0..7, vf 0..2047)')
    return '.SPARSE(1), ' + ', '.join(f'.S{i}({pf * 4096 + vf})' for i, (pf, vf) in enumerate(ids)) + ', '


def pn(n, k):
    return gen_shell.pk(n, k)


def main():
    a = sys.argv[1:]
    limit_ns = 4_000_000
    x_ns = None
    app = None
    if '--app' in a:
        k = a.index('--app')
        app = a[k + 1]
        del a[k:k + 2]
    no_flr = '--no-flr-done' in a
    if no_flr:
        a.remove('--no-flr-done')
    if '--x-tx-valid-ns' in a:
        k = a.index('--x-tx-valid-ns')
        x_ns = int(a[k + 1])
        del a[k:k + 2]
    if '--limit-ns' in a:
        k = a.index('--limit-ns')
        limit_ns = int(a[k + 1])
        del a[k:k + 2]
    if len(a) != 2:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    cfg = json.load(open(a[0]))
    name, mode, _, _, p0 = gen_shell.params(cfg)
    nports = len(P.BIF[mode])
    plist = [p0] + [gen_shell.params(cfg, k)[4] for k in range(1, nports)]
    sriov = any(gen_shell.is_sriov(p) for p in plist)
    cii = any(gen_shell.is_cii(p) for p in plist)
    if nports > 1 and (x_ns is not None or no_flr):
        raise SystemExit('gen_tb: --x-tx-valid-ns / --no-flr-done are single-port options')
    roles = gen_shell.roles_of(cfg)
    rp = roles[0] == 'rp'
    bp = roles[0] in P.BP_ROLES
    if rp or bp:
        app = 'rp'
    if app is None:
        app = 'sr' if (sriov or nports > 1 or any(p.get('FUNCS', 1) > 1 or p['X4'] for p in plist)) else 'ref'
    hp = rp and p0.get('HOT_PLUG', 0) != 0
    par = p0.get('PARITY', 0) != 0
    ptm = p0.get('PTM', 0) != 0
    rows = [(nm, d, w) for nm, d, w, _ in P.ports(mode, sriov, False, cii, rp, hp, par, ptm, roles)]
    names = {nm for nm, _, _ in rows}
    width = {nm: w for nm, _, w in rows}
    L = ['// GENERATED by tools/rtile/gen_tb.py; Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '`timescale 1ps/1ps', 'module tb;']
    for nm, d, w in rows:
        L.append(f'  wire {"[" + str(w - 1) + ":0] " if w > 1 else ""}{nm};')
    L.append("  reg perst_r = 1'b0;")
    L.append("  initial #100000 perst_r = 1'b1;")
    L.append(f'  initial if (!$test$plusargs("PCIE4_VFIO_SOCK")) begin #({limit_ns}000); $display("PCIE4: FAIL (testbench time limit {limit_ns} ns)"); $fatal(1); end')
    simple = dict(SIMPLE_RP if app == 'rp' else SIMPLE)
    rx_buses, tx_buses = dict(RX), dict(TX)
    if app == 'rp':
        rx_buses.update(RX_SR)
    if app == 'sr':
        simple.update(SIMPLE_SR)
        rx_buses.update(RX_SR)
    used = set()
    for k in range(nports):
        cls = P.BIF[mode][k]
        n = P.NSEG[cls]
        used.update(pn(v, k) for v in simple.values())
        for s_ in range(n):
            used.update(pn(f'p0_rx_st{s_}_{pat[0]}_o', k) for pat in rx_buses.values())
            used.update(pn(f'p0_tx_st{s_}_{pat[0]}_i', k) for pat in tx_buses.values())
    for k in range(nports):
        cls = P.BIF[mode][k]
        if par:
            used.update(pn(f'p0_tx_st{s_}_{x}_par_i', k) for s_ in range(P.NSEG[cls]) for x in ('data', 'hdr', 'prefix'))
        if ptm and k < P.PTM_PORTS:
            used.add(pn('p0_ptm_manual_update_i', k))
    for nm, d, w in rows:
        if d == 'input' and nm not in used:
            v = 'perst_r' if nm == 'pin_perst_n' else ("1'b1" if nm.endswith('_cold_perst_n_i') or nm.endswith('_warm_perst_n_i') else f"{w}'d0")
            L.append(f'  assign {nm} = {v};')
    # application buses, one set per port
    for k in range(nports):
        cls = P.BIF[mode][k]
        n = P.NSEG[cls]
        dw = 128 if cls in ('x4', 'x4w') else 256
        ew = 2 if cls in ('x4', 'x4w') else 3

        def wd(w):
            return dw if w == 'D' else ew if w == 'E' else w
        for bus, (sfx, w) in rx_buses.items():
            w = wd(w)
            L.append(f'  wire [{n * w - 1}:0] a{k}_{bus} = {{' + ', '.join(pn(f'p0_rx_st{s}_{sfx}_o', k) for s in reversed(range(n))) + '};')
        for bus, (sfx, w) in tx_buses.items():
            w = wd(w)
            L.append(f'  wire [{n * w - 1}:0] a{k}_{bus};')
            for s in range(n):
                nm = pn(f'p0_tx_st{s}_{sfx}_i', k)
                if nm not in names:
                    continue  # sop of segments 1 and 3 has no port
                src = f'a{k}_{bus}[{s * w + w - 1}:{s * w}]' if w > 1 else f'a{k}_{bus}[{s}]'
                if bus == 'tx_st_hvalid' and s == 0 and k == 0 and x_ns is not None:
                    L.append(f"  reg x_now = 1'b0;\n  initial #({x_ns}000) x_now = 1'b1;\n  assign {nm} = x_now ? 1'bx : {src};")
                else:
                    L.append(f'  assign {nm} = {src};')
    if par:
        L += ["  // Enable Parity Ports (guide 4.3.1.3 / 4.3.1.4): the application's TX parity is the XOR of every 32 bits of its buses (+RTILE_PAR_FAULT flips one header parity bit of the first TLP);",
              '  // the RX parity of the IP is checked against the same XOR whenever the segment carries data / a header / a prefix (not with +RTILE_RX_PAR_FAULT: the IP\'s own check of the injected corruption, bit 2 of 0x1319, is the rule RT-PA-02)',
              "  reg par_fault_done = 1'b0;", '  integer pfp;', '  initial if (!$value$plusargs("RTILE_PAR_FAULT_PORT=%d", pfp)) pfp = 0;']
        for k in range(nports):
            cls = P.BIF[mode][k]
            ndw = 4 if cls in ('x4', 'x4w') else 8
            for s_ in range(P.NSEG[cls]):
                dwid, hwid = ndw * 32, 128
                txd, txh, txp = pn(f'p0_tx_st{s_}_data_i', k), pn(f'p0_tx_st{s_}_hdr_i', k), pn(f'p0_tx_st{s_}_prefix_i', k)
                rxd, rxh, rxp = pn(f'p0_rx_st{s_}_data_o', k), pn(f'p0_rx_st{s_}_hdr_o', k), pn(f'p0_rx_st{s_}_prefix_o', k)
                dpar = ', '.join(f'^{txd}[{32 * j + 31}:{32 * j}]' for j in reversed(range(ndw)))
                hpar = ', '.join(f'^{txh}[{32 * j + 31}:{32 * j}]' for j in reversed(range(4)))
                L.append(f'  assign {pn(f"p0_tx_st{s_}_data_par_i", k)} = {{{dpar}}};')
                L.append(f'  assign {pn(f"p0_tx_st{s_}_hdr_par_i", k)} = {{{hpar}}} ^ ((pfp == {k} && !par_fault_done && $test$plusargs("RTILE_PAR_FAULT") && {pn(f"p0_tx_st{s_}_hvalid_i", k)}) ? 4\'d1 : 4\'d0);')
                L.append(f'  assign {pn(f"p0_tx_st{s_}_prefix_par_i", k)} = ^{txp};')
                rd = ', '.join(f'^{rxd}[{32 * j + 31}:{32 * j}]' for j in reversed(range(ndw)))
                rh = ', '.join(f'^{rxh}[{32 * j + 31}:{32 * j}]' for j in reversed(range(4)))
                L.append(f'  always @(posedge coreclkout_hip) begin')
                L.append(f'    if ({pn(f"p0_tx_st{s_}_hvalid_i", k)} && pfp == {k} && $test$plusargs("RTILE_PAR_FAULT")) par_fault_done <= 1\'b1;')
                L.append(f'    if (!$test$plusargs("RTILE_RX_PAR_FAULT") && {rxd.replace("_data_o", "_dvalid_o")} === 1\'b1 && {pn(f"p0_rx_st{s_}_data_par_o", k)} !== {{{rd}}}) begin $display("PCIE4: FAIL (RX data parity port {k} segment {s_})"); $fatal(1); end')
                L.append(f'    if (!$test$plusargs("RTILE_RX_PAR_FAULT") && {rxd.replace("_data_o", "_hvalid_o")} === 1\'b1 && {pn(f"p0_rx_st{s_}_hdr_par_o", k)} !== {{{rh}}}) begin $display("PCIE4: FAIL (RX header parity port {k} segment {s_})"); $fatal(1); end')
                L.append('  end')
    if ptm:
        L += ['  // PTM (guide 4.3.2): manual updates through ptm_manual_update_i (one cycle each); the result must arrive with a one-cycle clk_updated_o, ptm_context_valid_o low meanwhile,',
              '  // and ptm_local_clock_o must have advanced. +RTILE_PTM_FAULT holds ptm_manual_update_i for three cycles (RT-PT-01).']
        for k in range(min(nports, P.PTM_PORTS)):
            m, cv, cu, lc = (pn(f'p0_{x}', k) for x in ('ptm_manual_update_i', 'ptm_context_valid_o', 'clk_updated_o', 'ptm_local_clock_o'))
            L += [f'  reg ptm_m{k} = 1\'b0;', f'  assign {m} = ptm_m{k};', f'  integer ptm_n{k}, ptm_w{k}; reg [63:0] ptm_t{k}, ptm_last{k};',
                  f'  initial begin ptm_n{k} = 0; ptm_last{k} = 0;', f'    wait ({cv} === 1\'b1);', '    repeat (50) @(posedge coreclkout_hip);',
                  f'    while (ptm_n{k} < 3) begin', f'      ptm_t{k} = {lc};', f'      @(posedge coreclkout_hip); ptm_m{k} <= 1\'b1;',
                  f'      @(posedge coreclkout_hip); if (!$test$plusargs("RTILE_PTM_FAULT")) ptm_m{k} <= 1\'b0; else begin @(posedge coreclkout_hip); @(posedge coreclkout_hip); ptm_m{k} <= 1\'b0; end',
                  f'      repeat (4) @(posedge coreclkout_hip);', f'      if ({cv} !== 1\'b0) begin $display("PCIE4: FAIL (PTM port {k}: ptm_context_valid_o did not fall during the dialogue)"); $fatal(1); end',
                  f'      ptm_w{k} = 0; while ({cu} !== 1\'b1 && ptm_w{k} < 4000) begin @(posedge coreclkout_hip); ptm_w{k} = ptm_w{k} + 1; end',
                  f'      if ({cu} !== 1\'b1) begin $display("PCIE4: FAIL (PTM port {k}: no clk_updated_o)"); $fatal(1); end',
                  f'      @(posedge coreclkout_hip); #1;', f'      if ({cu} !== 1\'b0 || {cv} !== 1\'b1 || {lc} <= ptm_t{k}) begin $display("PCIE4: FAIL (PTM port {k}: clk_updated_o pulse, ptm_context_valid_o or the local clock after the dialogue)"); $fatal(1); end',
                  f'      ptm_last{k} = {lc}; ptm_n{k} = ptm_n{k} + 1; repeat (300) @(posedge coreclkout_hip);', '    end',
                  f'    $display("RTILE: PTM port {k}: %0d manual update(s), local clock %0d ns after the last", ptm_n{k}, ptm_last{k});', '  end']
            lu = pn('p0_reset_status_n_o', k)
            L += [f'  initial if ($test$plusargs("RTILE_PTM_EARLY")) begin wait ({lu} === 1\'b1); repeat (3) @(posedge coreclkout_hip); ptm_m{k} <= 1\'b1; @(posedge coreclkout_hip); ptm_m{k} <= 1\'b0; end']
    L.append(f'  {name} dut (')
    L.append(',\n'.join(f'    .{nm}({nm})' for nm, _, _ in rows))
    L.append('  );')
    for k in range(nports):
        p = plist[k]
        cls = P.BIF[mode][k]
        n = P.NSEG[cls]
        msix = f".MSIX_NV({min(p['MSIX_TABLE_SIZE'], 256)}), .MSIX_TBL_OFF({p['MSIX_TABLE_OFFSET'] if p['MSIX_ENABLE'] else 0}), .MSIX_PBA_OFF({p['MSIX_PBA_OFFSET'] if p['MSIX_ENABLE'] else 0})"
        inst = 'app' if nports == 1 else f'app_p{k}'
        if app == 'rp' and roles[k] in P.BP_ROLES:
            # TL Bypass (guide 3.3): the user logic is the Transaction Layer: rtl/rtile_rp_ref with BP = 1 (Downstream: the root port application with its own requester ID) or UP = 1 (Upstream:
            # rtl/ptile_up_ref, the Transaction Layer of an upstream port)
            L.append(f"  rtile_rp_ref #(.NSEG({n}), .SDW({4 if cls in ('x4', 'x4w') else 8}), .PORTID({k}), .BP({1 if roles[k] == 'dn' else 0}), .UP({1 if roles[k] == 'up' else 0})) {inst} (")
        elif app == 'rp':
            L.append(f"  rtile_rp_ref #(.NSEG({n}), .SDW({4 if cls in ('x4', 'x4w') else 8}), .PORTID({k}), .AER(1), .HP({1 if pn('p0_sys_atten_button_pressed_i', k) in names else 0}), .SLOT({1 if pn('p0_sys_atten_button_pressed_i', k) in names else 0}), .UEC(1), .PM(1)) {inst} (")
        elif app == 'ref':
            L.append(f"  rtile_ref #(.NSEG({n}), {msix}) {inst} (")
        else:
            vfs = ', '.join(f'.V{j}({p.get(f"VF_COUNT_{j}", 0)})' for j in range(8))
            has_cii = pn('p0_cii_req_o', k) in names
            L.append(f"  rtile_ref_sr #(.NSEG({n}), .SDW({4 if cls in ('x4', 'x4w') else 8}), .NPF({p.get('FUNCS', 1)}), {vfs}, {sparse_vfs(cfg)}{msix}, "
                     f".CII({1 if has_cii else 0}), .VSEC({1 if has_cii else 0}), .PORTID({k}), .BIFW({1 if cls in ('x8w', 'x4w') else 0}), .VFRD({1 if p.get('VF_COUNT_0', 0) else 0})) {inst} (")
        conn = []
        for kk, v in simple.items():
            nm = pn(v, k)
            if nm == 'p0_flr_completed_pf_i' and no_flr:
                conn.append(f'    .{kk}()')
            elif nm in names:
                conn.append(f'    .{kk}({nm})')
            elif kk in SR_IN:
                conn.append(f"    .{kk}({SR_IN[kk]}'d0)")
            else:
                conn.append(f'    .{kk}()')
        conn += [f'    .{bus}(a{k}_{bus})' for bus in list(rx_buses) + list(tx_buses)]
        L.append(',\n'.join(conn))
        L.append('  );')
    if no_flr:
        L.append("  assign p0_flr_completed_pf_i = 8'd0;")
    L.append('endmodule')
    open(a[1], 'w').write('\n'.join(L) + '\n')
    print(f'gen_tb: {a[1]}: tb with {name} ({mode}{", SR-IOV" if sriov else ""}{", Root Port" if rp else ""}{", TL Bypass " + "/".join(roles) if bp else ""}) + {nports} x {"rtile_rp_ref" if app == "rp" else "rtile_ref" if app == "ref" else "rtile_ref_sr"}')


if __name__ == '__main__':
    main()
