#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the Intel R-tile Avalon-ST shell (docs/ref/intel_rtile_ports.md): a module with the IP's name and exactly the port list of the
table (tools/rtile/ports.py) for the configured mode, containing coreclkout_hip and slow_clk generation, the PERST/ninit_done reset
conversion, the tie-offs listed in the header and the `rtile_carc::RtileCore` foreign instance (crate rtile-carc).

Usage: gen_shell.py <config.json> <out.sv>
Config (flat JSON): Component_Name, rtile_mode (x8 | x16 | x16w), coreclkout_mhz, link_gen (1..4: Gen5 runs as Gen4 [I]), PF0_VENDOR_ID, PF0_DEVICE_ID,
PF0_SUBSYSTEM_*, PF0_CLASS_CODE, pf0_bar<i>_size / pf0_bar<i>_flags, msi / msix / interrupt-pin / dsn fields as the P-tile samples.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import ports as P  # noqa: E402
import importlib.util  # noqa: E402

# the P-tile generator's configuration parameters (vendor/device ID, BARs, MSI, MSI-X, ...) are shared; it only uses P.MODES of `ports`
_spec = importlib.util.spec_from_file_location('ptile_gen_shell', os.path.join(HERE, '..', 'ptile', 'gen_shell.py'))
GP = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(GP)


def expand(names, mode):
    out = []
    for n in names:
        out += P.seg_names(n, mode)
    return out


CORE_IN_T = (['p0_rx_st_ready_i'] + [f'p0_tx_st<N>_{s}_i' for s in ('data', 'hdr', 'prefix', 'sop', 'eop', 'dvalid', 'hvalid', 'pvalid')]
             + [f'p0_rx_st_{k}crdt_{s}_i' for k in 'hd' for s in ('update', 'update_cnt', 'init')] + [f'p0_tx_st_{k}crdt_init_ack_i' for k in 'hd']
             + ['p0_app_int_i', 'p0_hip_reconfig_address_i', 'p0_hip_reconfig_read_i', 'p0_flr_completed_pf_i'])
CORE_OUT_T = ([f'p0_rx_st<N>_{s}_o' for s in ('data', 'hdr', 'prefix', 'sop', 'eop', 'dvalid', 'hvalid', 'pvalid', 'empty', 'bar', 'pfnum', 'vfnum', 'vfactive')]
              + ['p0_tx_st_ready_o'] + [f'p0_rx_st_{k}crdt_init_ack_o' for k in 'hd'] + [f'p0_tx_st_{k}crdt_{s}_o' for k in 'hd' for s in ('update', 'update_cnt', 'init')]
              + ['p0_app_int_ready_o', 'p0_msi_pnd_ready_o', 'p0_hip_reconfig_readdata_o', 'p0_hip_reconfig_readdatavalid_o', 'p0_hip_reconfig_waitrequest_o',
                 'p0_link_up_o', 'p0_dl_up_o', 'p0_ltssm_state_delay_o', 'p0_reset_status_n_o', 'p0_slow_reset_status_n_o', 'p0_ip_rst_n_o', 'p0_flr_rcvd_pf_o'])
SV_OUT = {'coreclkout_hip': 'free-running at coreclkout_mhz', 'slow_clk': 'coreclkout_hip / 2', 'pin_perst_n_o': 'the pin_perst_n input, passed through'}
TIED = {
    'tx_p_out': 'the link is inside the core (two engines exchanging lanes in Rust)', 'tx_n_out': 'the link is inside the core',
    'p0_flr_rcvd_vf_o': 'no SR-IOV', 'p0_flr_rcvd_pf_num_o': 'no SR-IOV', 'p0_flr_rcvd_vf_num_o': 'no SR-IOV',
}
UNREAD = {
    'refclk0': 'no PHY', 'refclk1': 'no PHY', 'rx_p_in': 'the link is inside the core', 'rx_n_in': 'the link is inside the core',
    'p0_cold_perst_n_i': 'per-controller resets are not modelled', 'p0_warm_perst_n_i': '-',
    'p0_msi_pnd_func_i': 'MSI pending bits are accepted (p0_msi_pnd_ready_o is always high) and not modelled', 'p0_msi_pnd_addr_i': '-', 'p0_msi_pnd_byte_i': '-',
    'p0_hip_reconfig_write_i': 'writes through the reconfiguration interface are accepted and ignored', 'p0_hip_reconfig_writedata_i': '-',
    'p0_flr_completed_vf_i': 'no SR-IOV', 'p0_flr_completed_pf_num_i': 'no SR-IOV', 'p0_flr_completed_vf_num_i': 'no SR-IOV',
}
SV_IN = {'pin_perst_n': 'PERST# (active low); with ninit_done low it releases the engines', 'ninit_done': 'active low "FPGA not configured"'}


def params(c):
    mode = c.get('rtile_mode', 'x16')
    if mode not in P.MODES:
        raise SystemExit(f'gen_shell: rtile_mode {mode}: want x8, x16 or x16w')
    lw = 8 if mode == 'x8' else 16
    pc = dict(c)
    pc['ptile_mode'] = 'x8' if mode == 'x8' else 'x16'
    pc['link_width'] = lw
    pc.setdefault('coreclkout_mhz', 400)
    pc.setdefault('link_gen', 4)
    name, _, half, mhz, p = GP.params(pc)
    p['NSEG'] = P.NSEG[mode]
    p['RT_MODE'] = P.MODES.index(mode)
    return c.get('Component_Name', 'rtile_pcie_0'), mode, half, mhz, p


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def generate(cfg_path, out_path):
    c = json.load(open(cfg_path))
    name, mode, half, mhz, p = params(c)
    if not re.fullmatch(r'[A-Za-z_]\w*', name):
        raise SystemExit(f'gen_shell: Component_Name {name!r} is not a module name')
    rows = [(n, d, w) for n, d, w, _ in P.ports(mode)]
    width = {n: w for n, _, w in rows}
    dirs = {n: d for n, d, _ in rows}
    core_in, core_out = expand(CORE_IN_T, mode), expand(CORE_OUT_T, mode)
    for n, d, _ in rows:
        sets = [n in core_out, n in SV_OUT, n in TIED] if d == 'output' else [n in core_in, n in UNREAD, n in SV_IN]
        if sum(sets) != 1:
            raise SystemExit(f'gen_shell: port {n} ({d}) is {"unaccounted for" if sum(sets) == 0 else "claimed twice"}')
    for n in core_out + core_in + list(TIED) + list(UNREAD) + list(SV_OUT) + list(SV_IN):
        if n not in dirs:
            raise SystemExit(f'gen_shell: {n} is not a port of the table')
    segs = {'x8': 'one 256-bit segment', 'x16': 'two 256-bit segments', 'x16w': 'four 256-bit segments'}[mode]
    L = [f'// {name}: Intel R-tile Avalon-ST IP for PCI Express shell for Carcilator. GENERATED by tools/rtile/gen_shell.py from {os.path.basename(cfg_path)};',
         '// do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '//',
         f'// Configuration: {mode} ({segs}), Gen{p["LINK_GEN"]} x{p["LINK_WIDTH"]}, coreclkout_hip {mhz:g} MHz. Ports: docs/ref/intel_rtile_ports.md (Intel/Altera 683501 v26.1.1).',
         '// Behind the ports: crates/rtile-carc (RtileCore, a Carcilator foreign module) on the pcie4 transaction core (through the bridge shared with the',
         '// P-tile shell): the endpoint engine linked to a root-complex engine running the host program chosen with +PCIE4_HOST=<name>; +RTILE_CHECK runs',
         '// the Avalon-ST protocol checker.', '//', '// Outputs tied to 0:']
    for n in [r[0] for r in rows if r[0] in TIED]:
        L.append(f'//   {n:<40} {TIED[n]}')
    L.append('// Inputs not read:')
    for n in [r[0] for r in rows if r[0] in UNREAD]:
        L.append(f'//   {n:<46} {UNREAD[n]}')
    L += ['', '`timescale 1ps/1ps', '']
    core_ports = ([('input', 'coreclkout_hip', 1), ('input', 'slow_clk', 1), ('input', 'sys_reset_n', 1)] + [('input', n, width[n]) for n in core_in]
                  + [('output', n, width[n]) for n in core_out])
    L.append('(* carc_foreign = "rtile_carc::RtileCore", carc_clock = "coreclkout_hip" *)')
    L.append(f'module {name}_core')
    L.append('#(')
    pl = list(p.items())
    for k, (pn, pv) in enumerate(pl):
        L.append(f'  parameter longint {pn} = {pv}' + (',' if k + 1 < len(pl) else ''))
    L.append(')')
    L.append('(')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'  {decl(d, wd)} {n}' + (',' if k + 1 < len(core_ports) else ''))
    L += [');', 'endmodule', '', f'module {name} (']
    for k, (n, d, _) in enumerate(rows):
        L.append(f'  {decl(d, width[n])} {n}' + (',' if k + 1 < len(rows) else ''))
    L += [');', '', f'  // coreclkout_hip: free-running at {mhz:g} MHz; slow_clk: divide-by-2 (the guide: 2 or 4)', "  reg clk_r = 1'b0;", f'  always #{half} clk_r = ~clk_r;',
          "  reg slow_r = 1'b0;", '  always @(posedge clk_r) slow_r <= ~slow_r;', '  assign coreclkout_hip = clk_r;', '  assign slow_clk = slow_r;',
          '  assign pin_perst_n_o = pin_perst_n;',
          '  // the engines run once PERST# is released and the device is configured', "  wire sys_reset_n = (pin_perst_n === 1'b1) && (ninit_done === 1'b0);", '',
          f'  {name}_core #(']
    for k, (pn, _) in enumerate(pl):
        L.append(f'    .{pn}({p[pn]})' + (',' if k + 1 < len(pl) else ''))
    L.append('  ) core (')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'    .{n}({n})' + (',' if k + 1 < len(core_ports) else ''))
    L += ['  );', '']
    for n in [r[0] for r in rows if r[0] in TIED]:
        L.append(f"  assign {n} = {width[n]}'d0;")
    L.append('endmodule')
    open(out_path, 'w').write('\n'.join(L) + '\n')
    return name, mode


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, m = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {m}')
