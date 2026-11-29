#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The user-facing port table of Intel's R-tile Avalon-ST IP for PCI Express (EP, port 0), as data (single source of truth).

Transcribed from the public user guide, Intel/Altera document 683501 "R-Tile Avalon Streaming IP for PCI Express User Guide", version
26.1.1 (2026-10-23), section/table cited per row. `gen_ports_md()` renders docs/ref/intel_rtile_ports.md; gen_shell.py and check_ports.py
read the same table. Names are the guide's with X = 0 (the x16 core): `p0_rx_st<N>_data_o`, N = segment. The guide spells the same
signal several ways (`pX_`, `p<n>_`, `_p0/1` for the CII); every spelling that is a choice is flagged I.

Modes: `x8` = one 256-bit segment (x8 single-width), `x16` = two segments (x16 single-width), `x16w` = four segments (x16 double-width;
Gen5 1x16 only offers this one, guide Tbl 49/50). Widths are per segment: data 256, header 128, prefix 32.
"""
import json
import os
import sys

G = '683501 v26.1.1'
MODES = ('x8', 'x16', 'x16w')
NSEG = {'x8': 1, 'x16': 2, 'x16w': 4}
LANES = {'x8': 8, 'x16': 16, 'x16w': 16}

# credit counters: header P, NP, CPL then data P, NP, CPL
R = []


def row(name, d, w, grp, src, flag='', note='', modes=MODES):
    R.append(dict(name=name, dir=d, w=w, group=grp, src=src, flag=flag, note=note, modes=modes))


# ---- clocks and resets (4.1)
S = f'{G} 4.1.1 Tbl 46'
row('coreclkout_hip', 'output', 1, 'clock', S, '', 'Application clock (Gen3/4 250/275/300 MHz, Gen5 400..500 MHz)')
row('slow_clk', 'output', 1, 'clock', S, 'I', 'divide-by-2 of coreclkout_hip in the shell; interrupt, FLR, reconfiguration and status ports are timed by it')
row('refclk0', 'input', 1, 'clock', S, 'I', 'guide: refclk0..2 per controller group; the shell reads none (no PHY)')
row('refclk1', 'input', 1, 'clock', S, 'I', 'as refclk0')
S = f'{G} 4.1.2 Tbl 47'
row('pin_perst_n', 'input', 1, 'reset', S, '', 'PERST# from the board')
row('pin_perst_n_o', 'output', 1, 'reset', S, '', 'PERST# as seen by the fabric (the shell passes it through)')
row('ninit_done', 'input', 1, 'reset', S, '', 'high = FPGA not yet configured')
row('p0_reset_status_n_o', 'output', 1, 'reset', S, '', 'low until PERST# is released and the hard IP is out of reset; sync to coreclkout_hip')
row('p0_slow_reset_status_n_o', 'output', 1, 'reset', S, '', 'the same in the slow_clk domain')
row('p0_cold_perst_n_i', 'input', 1, 'reset', S, '', 'per-controller cold reset; tie 1 when unused (the shell ignores it)')
row('p0_warm_perst_n_i', 'input', 1, 'reset', S, '', 'per-controller warm reset; tie 1 when unused (the shell ignores it)')
row('p0_ip_rst_n_o', 'output', 1, 'reset', S, '', 'hard reset controller status for the controller')
# ---- serial (4.2)
S = f'{G} 4.2'
row('tx_p_out', 'output', 'lanes', 'serial', S)
row('tx_n_out', 'output', 'lanes', 'serial', S)
row('rx_p_in', 'input', 'lanes', 'serial', S)
row('rx_n_in', 'input', 'lanes', 'serial', S)
# ---- Avalon-ST RX (4.3.1.3 Tbl 56): per segment
S = f'{G} 4.3.1.3 Tbl 56'
for sfx, d, w, note in (('data_o', 'output', 256, 'one 256-bit slice per segment'), ('hdr_o', 'output', 128, 'DW0 in bits [127:96] [I: header format option not modelled]'),
                        ('prefix_o', 'output', 32, 'first TLP prefix, big endian; zero if none'), ('sop_o', 'output', 1, ''), ('eop_o', 'output', 1, ''),
                        ('dvalid_o', 'output', 1, 'data valid'), ('hvalid_o', 'output', 1, 'header valid'), ('pvalid_o', 'output', 1, 'prefix valid'),
                        ('empty_o', 'output', 3, 'unused DWs of the eop slot, from the MSB end'), ('bar_o', 'output', 3, 'valid with sop'),
                        ('pfnum_o', 'output', 3, 'valid with sop'), ('vfnum_o', 'output', 11, 'valid with vfactive and sop'), ('vfactive_o', 'output', 1, 'valid with sop')):
    row(f'p0_rx_st<N>_{sfx}', d, w, 'rx', S, '', note)
row('p0_rx_st_ready_i', 'input', 1, 'rx', S, '', 'must be tied high (RX flow control is by credits)')
# ---- Avalon-ST TX (4.3.1.4 Tbl 58)
S = f'{G} 4.3.1.4 Tbl 58'
for sfx, d, w, note in (('data_i', 'input', 256, ''), ('hdr_i', 'input', 128, 'the IP supplies the requester / completer bus and device'), ('prefix_i', 'input', 32, 'big endian; zero if none'),
                        ('sop_i', 'input', 1, 'segments 0 and 2 only'), ('eop_i', 'input', 1, ''), ('dvalid_i', 'input', 1, ''), ('hvalid_i', 'input', 1, ''), ('pvalid_i', 'input', 1, '')):
    row(f'p0_tx_st<N>_{sfx}', d, w, 'tx', S, '', note)
row('p0_tx_st_ready_o', 'output', 1, 'tx', S, '', 'no fixed latency: valid drops within 16 cycles of ready falling')
# ---- credits (4.3.1.2.4 Tbl 54, 4.3.1.2.5 Tbl 55)
S = f'{G} 4.3.1.2.4 Tbl 54'
for k, (wu, wc) in (('h', (3, 6)), ('d', (3, 12))):
    row(f'p0_rx_st_{k}crdt_update_i', 'input', wu, 'credit', S, '', 'application grants credits [0] P [1] NP [2] CPL')
    row(f'p0_rx_st_{k}crdt_update_cnt_i', 'input', wc, 'credit', S, '', 'credits released: 2 bits (header, max 3) or 4 bits (data, max 15) per type')
    row(f'p0_rx_st_{k}crdt_init_i', 'input', wu, 'credit', S, '', 'application: initialisation phase')
    row(f'p0_rx_st_{k}crdt_init_ack_o', 'output', wu, 'credit', S, '', 'IP: ready for the initialisation')
S = f'{G} 4.3.1.2.5 Tbl 55'
for k, (wu, wc) in (('h', (3, 6)), ('d', (3, 12))):
    row(f'p0_tx_st_{k}crdt_update_o', 'output', wu, 'credit', S, '', 'IP reports the link partner\'s credits [0] P [1] NP [2] CPL')
    row(f'p0_tx_st_{k}crdt_update_cnt_o', 'output', wc, 'credit', S, '', 'credits released (header max 3, data max 15)')
    row(f'p0_tx_st_{k}crdt_init_o', 'output', wu, 'credit', S, '', 'IP: initialisation phase')
    row(f'p0_tx_st_{k}crdt_init_ack_i', 'input', wu, 'credit', S, '', 'application: ready for the initialisation')
# ---- interrupts (4.3.4)
S = f'{G} 4.3.4.1 Tbl 65'
row('p0_app_int_i', 'input', 8, 'irq', S, '', 'slow_clk; legacy INTx per PF; hold until app_int_ready_o')
row('p0_app_int_ready_o', 'output', 8, 'irq', S, '', 'slow_clk; one bit per PF')
S = f'{G} 4.3.4.2 Tbl 66'
row('p0_msi_pnd_func_i', 'input', 3, 'irq', S, '', 'slow_clk; Ports 0 and 1 only')
row('p0_msi_pnd_addr_i', 'input', 2, 'irq', S)
row('p0_msi_pnd_byte_i', 'input', 8, 'irq', S)
row('p0_msi_pnd_ready_o', 'output', 1, 'irq', S)
# ---- Hard IP reconfiguration (4.3.5 Tbl 69)
S = f'{G} 4.3.5 Tbl 69'
row('p0_hip_reconfig_address_i', 'input', 32, 'reconfig', S, '', '[31:21] VF number, [19:17] PF number, [16] VF active, [15:0] register offset')
row('p0_hip_reconfig_read_i', 'input', 1, 'reconfig', S, '', 'not pipelined')
row('p0_hip_reconfig_readdata_o', 'output', 8, 'reconfig', S)
row('p0_hip_reconfig_readdatavalid_o', 'output', 1, 'reconfig', S)
row('p0_hip_reconfig_write_i', 'input', 1, 'reconfig', S, 'I', 'writes are accepted and ignored by the shell')
row('p0_hip_reconfig_writedata_i', 'input', 8, 'reconfig', S)
row('p0_hip_reconfig_waitrequest_o', 'output', 1, 'reconfig', S)
# ---- status (4.3.10 Tbl 76), FLR (4.3.12 Tbl 78)
S = f'{G} 4.3.10 Tbl 76'
row('p0_link_up_o', 'output', 1, 'status', S)
row('p0_dl_up_o', 'output', 1, 'status', S)
row('p0_ltssm_state_delay_o', 'output', 6, 'status', S, '', 'slow_clk; delayed LTSSM state (6\'h11 = S_L0)')
S = f'{G} 4.3.12 Tbl 78'
row('p0_flr_rcvd_pf_o', 'output', 8, 'flr', S, '', 'slow_clk; a pulse')
row('p0_flr_rcvd_vf_o', 'output', 1, 'flr', S)
row('p0_flr_rcvd_pf_num_o', 'output', 3, 'flr', S)
row('p0_flr_rcvd_vf_num_o', 'output', 11, 'flr', S)
row('p0_flr_completed_pf_i', 'input', 8, 'flr', S, '', 'slow_clk; a one-cycle pulse')
row('p0_flr_completed_vf_i', 'input', 1, 'flr', S)
row('p0_flr_completed_pf_num_i', 'input', 3, 'flr', S)
row('p0_flr_completed_vf_num_i', 'input', 11, 'flr', S)
# ---- optional, documented only
S = f'{G} 4.3.8 Tbl 72'
for n, d, w in (('cii_req_o', 'output', 1), ('cii_hdr_poisoned_o', 'output', 1), ('cii_hdr_first_be_o', 'output', 4), ('cii_func_num_o', 'output', 3),
                ('cii_wr_vf_active_o', 'output', 1), ('cii_vf_num_o', 'output', 11), ('cii_wr_o', 'output', 1), ('cii_addr_o', 'output', 10),
                ('cii_dout_o', 'output', 32), ('cii_override_en_i', 'input', 1), ('cii_override_din_i', 'input', 32), ('cii_halt_i', 'input', 1)):
    row('p0_' + n, d, w, 'cii', S, 'opt', 'Configuration Intercept Interface (EP): not modelled; the guide names the ports pX_cii_* and cii_halt_p0/1 `I`')
for n, d, w in (('rx_st<N>_data_par_o', 'output', 8), ('rx_st<N>_hdr_par_o', 'output', 4), ('rx_st<N>_prefix_par_o', 'output', 1),
                ('tx_st<N>_data_par_i', 'input', 8), ('tx_st<N>_hdr_par_i', 'input', 4), ('tx_st<N>_prefix_par_i', 'input', 1)):
    row('p0_' + n, d, w, 'parity', f'{G} 4.3.1.3 / 4.3.1.4', 'opt', 'parity option (one bit per DW)')
for n, d, w in (('pm_state_o', 'output', 3), ('pm_dstate_o', 'output', 32), ('apps_pm_xmt_pme_i', 'input', 8), ('app_err_valid_i', 'input', 1),
                ('app_err_info_i', 'input', 13), ('app_err_hdr_i', 'input', 32), ('app_err_func_num_i', 'input', 3)):
    row('p0_' + n, d, w, 'misc', f'{G} 4.3.6 / 4.3.9', 'opt', 'power management / error interface: not modelled')


def seg_names(name, mode):
    if '<N>' not in name:
        return [name]
    out = []
    for n in range(NSEG[mode]):
        if name.endswith('_sop_i') and n not in (0, 2):
            continue
        out.append(name.replace('<N>', str(n)))
    return out


def ports(mode, include_opt=False):
    """[(name, dir, width, row)] for `mode` in the table's order: the default ports, or with include_opt only the optional ones."""
    out = []
    for r in R:
        if (r['flag'] == 'opt') != include_opt:
            continue
        w = LANES[mode] if r['w'] == 'lanes' else r['w']
        for nm in seg_names(r['name'], mode):
            out.append((nm, r['dir'], w, r))
    return out


def gen_ports_md():
    L = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# Intel R-tile Avalon-ST IP for PCI Express: user-facing ports (EP, port 0)', '',
         'GENERATED by `tools/rtile/ports.py --md`; do not edit. Source of truth for the port-exact shell (`tools/rtile/gen_shell.py`) and its',
         're-check (`tools/rtile/check_ports.py`).', '',
         '**Source document**: Intel/Altera 683501, "R-Tile Avalon Streaming IP for PCI Express User Guide", version 26.1.1, dated 2026-10-23, read',
         'as the HTML topics of https://docs.altera.com/r/docs/683501/ (no PDF obtainable); local copy',
         '`/mnt/ssd/carc-models-specs/intel-pcie/rtile-683501-26.1.1.txt`. Names and widths are the guide\'s, **not** read back from a generated IP;',
         'every row whose spelling or width is a choice carries `I`. Rules: `docs/ref/intel_rtile_rules.md`. Differences from the P-tile (`intel_ptile_ports.md`):',
         '(1) up to four segments, each with separate `hvalid`/`dvalid`/`pvalid`; (2) `rx_st_ready_i` tied high, RX flow control by the credit',
         'handshake the application drives; (3) TX credits are an init/ack/update handshake, not a cumulative limit bus; (4) **no `tl_cfg` bus**: the',
         'configuration is read through the Hard IP reconfiguration interface (Avalon-MM, 8-bit) or the Configuration Intercept Interface;',
         '(5) interrupt, FLR, reconfiguration and status ports run on `slow_clk`; (6) the endpoint IDs are inserted by the IP.', '',
         '## Modes', '',
         '`x8`: one segment (256-bit data), 8 lanes. `x16`: two segments (512-bit), 16 lanes. `x16w`: four segments (1024-bit), 16 lanes. `<N>` is the segment',
         'number; `tx_st<N>_sop_i` exists for segments 0 and 2 only (guide 4.3.1.4). Port 0 only; ports 1..3 and 2x8 / 4x4 bifurcation are not generated (gap).', '',
         '| port | dir | x8 | x16 | x16w | group | source | note |', '|---|---|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'opt':
            continue
        w = [r['w'] if r['w'] != 'lanes' else LANES[m] for m in MODES]
        cnt = [len(seg_names(r['name'], m)) for m in MODES]
        cell = lambda i: str(w[i]) if cnt[i] == 1 else f'{w[i]} x {cnt[i]}'
        L.append(f"| `{r['name']}` | {r['dir']} | {cell(0)} | {cell(1)} | {cell(2)} | {r['group']} | {r['src']} | {('**I** ' if r['flag'] == 'I' else '') + r['note']} |")
    L += ['', '## Optional interfaces (documented, not generated)', '', '| port | dir | width | source |', '|---|---|---|---|']
    for r in R:
        if r['flag'] == 'opt':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w']} | {r['src']} |")
    L += ['', ' '.join(f'{len(ports(m))} default ports in {m} mode,' for m in MODES).rstrip(',') + '.', '',
          '## Formats and handshakes (guide 4.3.1)', '',
          '* Per segment: header 128 bits (**DW0 in bits [127:96]** `I`: the guide\'s "PCIe Header format" option, Fig. 27/28, is a bitmap; this is the P-tile layout),',
          '  data 256 bits (first byte of a DW in the least significant byte), prefix 32 bits (Fmt [31:29], Type [28:24]).',
          '* A TLP with data is qualified by `dvalid`, a TLP without data by `hvalid`; `hvalid | dvalid` is the P-tile-compatible valid (4.3.1.1). `dvalid` may',
          '  deassert between `sop` and `eop` on RX. Segments are processed in index order, a TLP continues in the next segment, then segment 0 of the next cycle.',
          '* RX: up to three `sop` per cycle (Tbl 57); starts in any segment. TX: `sop` only in segments 0 and 2; `tx_st_ready_o` has no fixed latency: the',
          '  application drops valid within 16 cycles of ready falling (4.3.1.4); no idle cycle between `sop` and `eop` while ready is high.',
          '* Credits (4.3.1.2): per counter (PH NPH CPLH PD NPD CPLD) the sink asserts `init`, the source answers with `init_ack`, the sink sends `update` cycles whose',
          '  `cnt` is added to the source\'s counter (header <= 3, data <= 15 per cycle), `init` falls at least 2 cycles after the last `update`; infinite = one',
          '  `update` with count 0. A data credit is 16 bytes; a header credit covers header, prefix and digest.', '']
    return '\n'.join(L) + '\n'


def ports_json():
    return {'doc': '683501', 'version': '26.1.1', 'modes': {m: [{'name': n, 'dir': d, 'width': w, 'group': r['group'], 'src': r['src'], 'flag': r['flag']}
                                                                for n, d, w, r in ports(m) + ports(m, True)] for m in MODES}}


if __name__ == '__main__':
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    if '--md' in sys.argv:
        open(os.path.join(root, 'docs', 'ref', 'intel_rtile_ports.md'), 'w').write(gen_ports_md())
    if '--json' in sys.argv:
        json.dump(ports_json(), open(os.path.join(root, 'docs', 'ref', 'intel_rtile_ports.json'), 'w'), indent=1)
    if '--check' in sys.argv:
        md = open(os.path.join(root, 'docs', 'ref', 'intel_rtile_ports.md')).read()
        if md != gen_ports_md():
            raise SystemExit('intel_rtile_ports.md is stale: run tools/rtile/ports.py --md')
    print('ports: ' + ' '.join(f'{m} {len(ports(m))} (+{len(ports(m, True))} optional)' for m in MODES))
