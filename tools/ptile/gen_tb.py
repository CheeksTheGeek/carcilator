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
    'hip_address': 'p0_hip_reconfig_address_i', 'hip_read': 'p0_hip_reconfig_read_i', 'hip_write': 'p0_hip_reconfig_write_i', 'hip_writedata': 'p0_hip_reconfig_writedata_i',
    'hip_readdata': 'p0_hip_reconfig_readdata_o', 'hip_readdatavalid': 'p0_hip_reconfig_readdatavalid_o', 'hip_waitrequest': 'p0_hip_reconfig_waitrequest_o',
})
# application ports that are inputs of the application and may be missing in the shell (tied then); the rest of a missing port is left open
APP_SR_IN = {'cii_req': 1, 'cii_hdr_first_be': 4, 'cii_func_num': 3, 'cii_wr_vf_active': 1, 'cii_vf_num': 11, 'cii_wr': 1, 'cii_addr': 10, 'cii_dout': 32}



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
    rp = P.ROLE[mode] == 'rp'
    if rp:
        app = 'rp'
    if app is None:
        app = 'sr' if (sriov or nports > 1 or any(p.get('FUNCS', 1) > 1 or p['X4'] for p in plist)) else 'ref'
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode, sriov, False, cii)]
    width = {n: w for n, _, w in rows}
    L = ['// GENERATED by tools/ptile/gen_tb.py; Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '`timescale 1ps/1ps', 'module tb;']
    for n, d, w in rows:
        L.append(f'  wire {"[" + str(w - 1) + ":0] " if w > 1 else ""}{n};')
    L.append("  reg perst_r = 1'b0;")
    L.append("  initial #100000 perst_r = 1'b1;")
    L.append(f'  initial if (!$test$plusargs("PCIE4_VFIO_SOCK")) begin #({limit_ns}000); $display("PCIE4: FAIL (testbench time limit {limit_ns} ns)"); $fatal(1); end')
    base = APP_RP if app == 'rp' else APP if app == 'ref' else APP_SR
    amaps = [{k: gen_shell.pk(v, port) for k, v in base.items()} for port in range(nports)]
    used = {v for m in amaps for v in m.values() if v in width}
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
        if app == 'rp':
            L.append(f"  ptile_rp_ref #(.SDW({4 if cls == 'x4' else 8}), .PORTID({port})) {inst} (")
        elif app == 'ref':
            L.append(f"  ptile_ref #(.NSEG({nseg}), {msix}) {inst} (")
        else:
            vfs = ', '.join(f'.V{k}({p.get(f"VF_COUNT_{k}", 0)})' for k in range(8))
            L.append(f"  ptile_ref_sr #(.NSEG({nseg}), .SDW({4 if cls == 'x4' else 8}), .NPF({p.get('FUNCS', 1)}), {vfs}, {sparse_vfs(cfg)}{msix}, "
                     f".CII({1 if amaps[port]['cii_req'] in width else 0}), .VSEC({1 if amaps[port]['cii_req'] in width else 0}), .PORTID({port})) {inst} (")
        app_conn = []
        for k, v in amaps[port].items():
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
        if app == 'rp':
            # the R-tile steps of the Root Port application (irq_status, the hot plug inputs) are not used by the P-tile shell
            app_conn += ["    .irq_status(1'b0)"] + [f'    .{x}()' for x in ('sys_atten', 'sys_pwrfault', 'sys_cmdcpl', 'sys_predet', 'sys_mrl', 'sys_emi')]
        L.append(',\n'.join(app_conn))
        L.append('  );')
    if no_flr:
        L.append("  assign p0_flr_completed_pf_i = 8'd0;")
    L.append('endmodule')
    open(a[1], 'w').write('\n'.join(L) + '\n')
    print(f'gen_tb: {a[1]}: tb with {name} ({mode}{", SR-IOV" if sriov else ""}) + {nports} x {"ptile_rp_ref" if app == "rp" else "ptile_ref" if app == "ref" else "ptile_ref_sr"}')


if __name__ == '__main__':
    main()
