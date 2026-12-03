#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate a top-level testbench: the generated P-tile shell + a reference application per port connected by port name.

Usage: gen_tb.py <config.json> <out.sv> [--limit-ns N] [--no-flr-done] [--x-tx-valid-ns N] [--app ref|sr]
The reference application is rtl/ptile_ref (one function, 256 / 512-bit data) or, for an SR-IOV / multi-PF configuration, an x4 port or a bifurcated IP
(2x8, 4x4: one application instance per port), rtl/ptile_ref_sr (function-aware); --app forces one for a single-port IP. Every shell port the applications
do not use is tied 0 (inputs) or left open (outputs); pin_perst_n is released after 100 ns and ninit_done is 0. A simulated-time limit (--limit-ns,
default 4 ms) prints `PCIE4: FAIL (testbench time limit ...)` and stops with $fatal, so a hang never passes silently (not armed with +PCIE4_VFIO_SOCK=).
--no-flr-done: the application's flr_completed_pf is left open (the shell's FLR guard test). --x-tx-valid-ns N: from N ns the application's
tx_st_valid_i is X (a TL7 negative; single-port IP).
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import gen_shell  # noqa: E402
import ports as P  # noqa: E402

# application port -> shell port of Port 0 (the application's names are the IP's without p0_, directions reversed)
APP = {
    'clk': 'coreclkout_hip', 'reset_status_n': 'p0_reset_status_n', 'link_up': 'p0_link_up_o',
    'rx_st_data': 'p0_rx_st_data_o', 'rx_st_hdr': 'p0_rx_st_hdr_o', 'rx_st_sop': 'p0_rx_st_sop_o', 'rx_st_eop': 'p0_rx_st_eop_o',
    'rx_st_valid': 'p0_rx_st_valid_o', 'rx_st_empty': 'p0_rx_st_empty_o', 'rx_st_bar_range': 'p0_rx_st_bar_range_o', 'rx_st_ready': 'p0_rx_st_ready_i',
    'tx_st_data': 'p0_tx_st_data_i', 'tx_st_hdr': 'p0_tx_st_hdr_i', 'tx_st_tlp_prfx': 'p0_tx_st_tlp_prfx_i', 'tx_st_sop': 'p0_tx_st_sop_i',
    'tx_st_eop': 'p0_tx_st_eop_i', 'tx_st_valid': 'p0_tx_st_valid_i', 'tx_st_err': 'p0_tx_st_err_i', 'tx_st_ready': 'p0_tx_st_ready_o',
    'tl_cfg_ctl': 'p0_tl_cfg_ctl_o', 'tl_cfg_add': 'p0_tl_cfg_add_o', 'tl_cfg_func': 'p0_tl_cfg_func_o',
    'app_int': 'p0_app_int_i', 'flr_rcvd_pf': 'p0_flr_rcvd_pf_o', 'flr_completed_pf': 'p0_flr_completed_pf_i',
}
# the function-aware application: more ports
APP_SR = dict(APP)
APP_SR.update({
    'rx_st_func_num': 'p0_rx_st_func_num_o', 'rx_st_vf_active': 'p0_rx_st_vf_active_o', 'rx_st_vf_num': 'p0_rx_st_vf_num_o',
    'flr_rcvd_vf': 'p0_flr_rcvd_vf_o', 'flr_rcvd_pf_num': 'p0_flr_rcvd_pf_num_o', 'flr_rcvd_vf_num': 'p0_flr_rcvd_vf_num_o',
    'flr_completed_vf': 'p0_flr_completed_vf_i', 'flr_completed_pf_num': 'p0_flr_completed_pf_num_i', 'flr_completed_vf_num': 'p0_flr_completed_vf_num_i',
    'cii_req': 'p0_cii_req_o', 'cii_hdr_first_be': 'p0_cii_hdr_first_be_o', 'cii_func_num': 'p0_cii_func_num_o',
    'cii_wr_vf_active': 'p0_cii_wr_vf_active_o', 'cii_vf_num': 'p0_cii_vf_num_o', 'cii_wr': 'p0_cii_wr_o', 'cii_addr': 'p0_cii_addr_o',
    'cii_dout': 'p0_cii_dout_o', 'cii_override_en': 'p0_cii_override_en_i', 'cii_override_din': 'p0_cii_override_din_i', 'cii_halt': 'p0_cii_halt_i',
})
# the Root Port application (rtl/ptile_rp_ref, the x4 ports of the 4x4 mode): the ports of an endpoint application minus the EP-only ones, plus the Hard IP reconfiguration interface
APP_RP = {k: v for k, v in APP.items() if k not in ('app_int', 'flr_rcvd_pf', 'flr_completed_pf', 'tx_st_err', 'rx_st_bar_range')}
APP_RP.update({
    'tx_cdts_limit': 'p0_tx_cdts_limit_o', 'tx_cdts_idx': 'p0_tx_cdts_limit_tdm_idx_o', 'irq_status': 'p0_int_status_o',
    'sys_atten': 'p0_sys_atten_button_pressed_i', 'sys_pwrfault': 'p0_sys_pwr_fault_det_i', 'sys_cmdcpl': 'p0_sys_cmd_cpled_int_i', 'sys_predet': 'p0_sys_pre_det_state_i',
    'sys_mrl': 'p0_sys_mrl_sensor_state_i', 'sys_emi': 'p0_sys_eml_interlock_engaged_i', 'sys_mrlchg': 'p0_sys_mrl_sensor_chged_i', 'sys_predchg': 'p0_sys_pre_det_chged_i',
    'hip_address': 'p0_hip_reconfig_address_i', 'hip_read': 'p0_hip_reconfig_read_i', 'hip_write': 'p0_hip_reconfig_write_i', 'hip_writedata': 'p0_hip_reconfig_writedata_i',
    'hip_readdata': 'p0_hip_reconfig_readdata_o', 'hip_readdatavalid': 'p0_hip_reconfig_readdatavalid_o', 'hip_waitrequest': 'p0_hip_reconfig_waitrequest_o',
})
# application ports that are inputs of the application and may be missing in the shell (tied then); the rest of a missing port is left open
APP_SR_IN = {'irq_status': 1, 'cii_req': 1, 'cii_hdr_first_be': 4, 'cii_func_num': 3, 'cii_wr_vf_active': 1, 'cii_vf_num': 11, 'cii_wr': 1, 'cii_addr': 10, 'cii_dout': 32}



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
    import json
    cfg = json.load(open(a[0]))
    name, mode, _, _, p0 = gen_shell.params(cfg)
    nports = len(P.BIF[mode])
    plist = [p0] + [gen_shell.params(cfg, k)[4] for k in range(1, nports)]
    sriov = any(gen_shell.is_sriov(p) for p in plist)
    cii = any(gen_shell.is_cii(p) for p in plist)
    if nports > 1 and (x_ns is not None or no_flr):
        raise SystemExit('gen_tb: --x-tx-valid-ns / --no-flr-done are single-port options')
    roles = gen_shell.roles_of(cfg, mode)
    rp = roles[0] == 'rp'
    bp = any(r in P.BP_ROLES for r in roles)
    hp = rp and p0.get('HOT_PLUG', 0) != 0
    par = p0.get('PARITY', 0) != 0
    if rp or bp:
        app = 'rp'
    if app is None:
        app = 'sr' if (sriov or nports > 1 or any(p.get('FUNCS', 1) > 1 or p['X4'] for p in plist)) else 'ref'
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode, sriov, False, cii, rp, hp, par, roles)]
    width = {n: w for n, _, w in rows}
    L = ['// GENERATED by tools/ptile/gen_tb.py; Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '`timescale 1ps/1ps', 'module tb;']
    for n, d, w in rows:
        L.append(f'  wire {"[" + str(w - 1) + ":0] " if w > 1 else ""}{n};')
    L.append("  reg perst_r = 1'b0;")
    L.append("  initial #100000 perst_r = 1'b1;")
    L.append(f'  initial if (!$test$plusargs("PCIE4_VFIO_SOCK")) begin #({limit_ns}000); $display("PCIE4: FAIL (testbench time limit {limit_ns} ns)"); $fatal(1); end')
    # the application of each port: the Bypass ports and the Root Ports have the root port / upstream applications, an Endpoint port next to a Bypass port (x8x8 EP*/UP, UP/EP*) the function-aware endpoint one
    papp = [('sr' if roles[port] == 'ep' else 'rp') if bp else app for port in range(nports)]
    bases = [APP_RP if a_ == 'rp' else APP if a_ == 'ref' else APP_SR for a_ in papp]
    amaps = [{k: gen_shell.pk(v, port) for k, v in bases[port].items()} for port in range(nports)]
    used = {v for m in amaps for v in m.values() if v in width}
    if par:
        used.update(gen_shell.pk(f'p0_tx_st_{x}_par_i', k) for k in range(nports) for x in ('data', 'hdr', 'tlp_prfx'))
    for n, d, w in rows:
        if d == 'input' and n not in used:
            v = 'perst_r' if n == 'pin_perst_n' else f"{w}'d0"
            if n.endswith('_app_err_valid_i'):
                v = "1'b0"
            L.append(f'  assign {n} = {v};')
    tx_valid_net = amaps[0]['tx_st_valid']
    if x_ns is not None:
        L.append(f"  wire [{p0['X16'] + 1 - 1}:0] app_tx_valid;\n  reg x_now = 1'b0;\n  initial #({x_ns}000) x_now = 1'b1;\n  assign {tx_valid_net} = x_now ? {{{p0['X16'] + 1}{{1'bx}}}} : app_tx_valid;")
    L.append(f'  {name} dut (')
    L.append(',\n'.join(f'    .{n}({n})' for n, _, _ in rows))
    L.append('  );')
    for port in range(nports):
        p = plist[port]
        cls = P.BIF[mode][port]
        nseg = 2 if cls == 'x16' else 1
        msix = f".MSIX_NV({min(p['MSIX_TABLE_SIZE'], 256)}), .MSIX_TBL_OFF({p['MSIX_TABLE_OFFSET'] if p['MSIX_ENABLE'] else 0}), .MSIX_PBA_OFF({p['MSIX_PBA_OFFSET'] if p['MSIX_ENABLE'] else 0})"
        inst = 'app' if nports == 1 else f'app_p{port}'
        up_only = False
        if papp[port] == 'rp' and roles[port] in P.BP_ROLES:
            # TLP Bypass (guide 3.3): the user logic is the Transaction Layer: Downstream = the root port application with its own requester ID (rtl/ptile_rp_ref BP = 1), Upstream =
            # rtl/ptile_up_ref (the Transaction Layer of an upstream port); the x16 core's two-segment wrapper takes both through BP / UP
            bpd, upv = (1 if roles[port] == 'dn' else 0), (1 if roles[port] == 'up' else 0)
            if cls == 'x16':
                L.append(f"  ptile_rp_ref_x16 #(.NSEG(2), .SDW(8), .PORTID({port}), .CRED(1), .BP({bpd}), .UP({upv}), .LITE_ST(21'h104190)) {inst} (")
            elif upv:
                up_only = True
                L.append(f"  ptile_up_ref #(.SDW({4 if cls == 'x4' else 8}), .PORTID({port}), .LITE_ST(21'h104190)) {inst} (")
            else:
                L.append(f"  ptile_rp_ref #(.SDW({4 if cls == 'x4' else 8}), .PORTID({port}), .TLCFG(0), .CRED(1), .BP(1), .LITE_ST(21'h104190)) {inst} (")
        elif papp[port] == 'rp':
            hpp = 1 if hp else 0
            if cls == 'x16':
                L.append(f"  ptile_rp_ref_x16 #(.NSEG(2), .SDW(8), .PORTID({port}), .AER(1), .HP({hpp}), .HPCHG(1), .CRED(1)) {inst} (")
            else:
                L.append(f"  ptile_rp_ref #(.SDW({4 if cls == 'x4' else 8}), .PORTID({port}), .AER(1), .HP({hpp}), .HPCHG(1), .CRED(1)) {inst} (")
        elif papp[port] == 'ref':
            L.append(f"  ptile_ref #(.NSEG({nseg}), {msix}) {inst} (")
        else:
            vfs = ', '.join(f'.V{k}({p.get(f"VF_COUNT_{k}", 0)})' for k in range(8))
            L.append(f"  ptile_ref_sr #(.NSEG({nseg}), .SDW({4 if cls == 'x4' else 8}), .NPF({p.get('FUNCS', 1)}), {vfs}, {sparse_vfs(cfg)}{msix}, "
                     f".CII({1 if amaps[port]['cii_req'] in width else 0}), .VSEC({1 if amaps[port]['cii_req'] in width else 0}), .PORTID({port})) {inst} (")
        app_conn = []
        for k, v in amaps[port].items():
            if up_only and k not in ('clk', 'reset_status_n', 'link_up', 'rx_st_data', 'rx_st_hdr', 'rx_st_sop', 'rx_st_eop', 'rx_st_valid', 'rx_st_empty', 'rx_st_ready', 'tx_st_data',
                                     'tx_st_hdr', 'tx_st_tlp_prfx', 'tx_st_sop', 'tx_st_eop', 'tx_st_valid', 'tx_st_ready', 'hip_address', 'hip_read', 'hip_write', 'hip_writedata',
                                     'hip_readdata', 'hip_readdatavalid', 'hip_waitrequest'):
                continue
            if v == 'p0_flr_completed_pf_i' and no_flr:
                app_conn.append(f'    .{k}()')
            elif k == 'tx_st_valid' and x_ns is not None:
                app_conn.append(f'    .{k}(app_tx_valid)')
            elif v in width:
                app_conn.append(f'    .{k}({v})')
            elif k in APP_SR_IN:
                app_conn.append(f"    .{k}({APP_SR_IN[k]}'d0)")
            else:
                app_conn.append(f'    .{k}()')
        if papp[port] == 'rp' and not up_only:
            app_conn += ['    .pm_turnoff()', '    .init_rst()']   # (the R-tile's PME_Turn_Off / hot reset steps: not in the P-tile run)
        L.append(',\n'.join(app_conn))
        L.append('  );')
    if par:
        L += ["  // Enable Byte Parity Ports (guide 4.4): the application's TX parity is the parity (the XOR, [I]) of every byte of its buses (+PTILE_PAR_FAULT flips one header parity bit of the first TLP,",
              '  // of port +PTILE_PAR_FAULT_PORT=<k>, default 0); the IP\'s RX parity is checked against the same function whenever the segment carries data / a header (not with +PTILE_RX_PAR_FAULT: the IP\'s own check of the injected corruption, rx_par_err_o, is the rule PT-PA-02)',
              "  reg par_fault_done = 1'b0;", "  integer pfp;", '  initial if (!$value$plusargs("PTILE_PAR_FAULT_PORT=%d", pfp)) pfp = 0;']
        wset = set()
        for k in range(nports):
            sg_ = width[gen_shell.pk('p0_tx_st_sop_i', k)]
            wset.update(width[gen_shell.pk(n_, k)] for n_ in ('p0_tx_st_data_i', 'p0_tx_st_hdr_i', 'p0_tx_st_tlp_prfx_i'))
            wset.update(width[gen_shell.pk(n_, k)] // sg_ for n_ in ('p0_tx_st_data_i', 'p0_tx_st_hdr_i'))
        for w in sorted(wset):
            L.append(f'  function automatic [{w // 8 - 1}:0] bpar{w}(input [{w - 1}:0] d); integer i; begin for (i = 0; i < {w // 8}; i = i + 1) bpar{w}[i] = ^d[8*i +: 8]; end endfunction')
        for k in range(nports):
            q = lambda n_: gen_shell.pk(n_, k)
            segs = width[q('p0_tx_st_sop_i')]
            wd_, wh_, wp_ = (width[q(n_)] for n_ in ('p0_tx_st_data_i', 'p0_tx_st_hdr_i', 'p0_tx_st_tlp_prfx_i'))
            L.append(f"  assign {q('p0_tx_st_data_par_i')} = bpar{wd_}({q('p0_tx_st_data_i')});")
            L.append(f"  assign {q('p0_tx_st_hdr_par_i')} = bpar{wh_}({q('p0_tx_st_hdr_i')}) ^ ((pfp == {k} && !par_fault_done && $test$plusargs(\"PTILE_PAR_FAULT\") && |{q('p0_tx_st_sop_i')}) ? {wh_ // 8}'d1 : {wh_ // 8}'d0);")
            L.append(f"  assign {q('p0_tx_st_tlp_prfx_par_i')} = bpar{wp_}({q('p0_tx_st_tlp_prfx_i')});")
            L.append('  always @(posedge coreclkout_hip) begin')
            L.append(f"    if (|{q('p0_tx_st_sop_i')} && pfp == {k} && $test$plusargs(\"PTILE_PAR_FAULT\")) par_fault_done <= 1'b1;")
            for s_ in range(segs):
                rd, rh = q('p0_rx_st_data_o'), q('p0_rx_st_hdr_o')
                dseg, hseg = wd_ // segs, wh_ // segs
                sel = f'[{s_}]' if segs > 1 else ''
                L.append(f"    if (!$test$plusargs(\"PTILE_RX_PAR_FAULT\") && {q('p0_rx_st_valid_o')}{sel} === 1'b1 && {q('p0_rx_st_data_par_o')}[{s_ * dseg // 8} +: {dseg // 8}] !== bpar{dseg}({rd}[{s_ * dseg} +: {dseg}])) begin $display(\"PCIE4: FAIL (RX data parity port {k} segment {s_})\"); $fatal(1); end")
                L.append(f"    if (!$test$plusargs(\"PTILE_RX_PAR_FAULT\") && {q('p0_rx_st_valid_o')}{sel} === 1'b1 && {q('p0_rx_st_sop_o')}{sel} === 1'b1 && {q('p0_rx_st_hdr_par_o')}[{s_ * hseg // 8} +: {hseg // 8}] !== bpar{hseg}({rh}[{s_ * hseg} +: {hseg}])) begin $display(\"PCIE4: FAIL (RX header parity port {k} segment {s_})\"); $fatal(1); end")
            L.append('  end')
    if no_flr:
        L.append("  assign p0_flr_completed_pf_i = 8'd0;")
    L.append('endmodule')
    open(a[1], 'w').write('\n'.join(L) + '\n')
    print(f'gen_tb: {a[1]}: tb with {name} ({mode}{", SR-IOV" if sriov else ""}) + {nports} x {("ptile_rp_ref_x16" if P.BIF[mode][0] == "x16" else "ptile_rp_ref") if app == "rp" else "ptile_ref" if app == "ref" else "ptile_ref_sr"}')


if __name__ == '__main__':
    main()
