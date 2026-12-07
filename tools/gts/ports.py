#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The user-facing port table of Intel's GTS AXI Streaming IP for PCI Express (Agilex 5 / Agilex 3), as data (single source of truth).

Everything here is transcribed from the user guide, Intel/Altera document 813754 "GTS AXI Streaming IP for PCI Express User Guide: Agilex 5 and Agilex 3
FPGAs and SoCs" (2026.08.14), cited by table number per row (SRC); the guide's section numbers are used where its headings are numbered (4.8 AXI4-Stream Interface,
6.2 .. 6.17). `gen_ports_md()` renders docs/ref/intel_gts_ports.md, `ports_json()` the JSON the shell generator and the port re-check read. Names are the guide's: the
per-port interfaces are `p<n>_...` (p0 = port 0; port 1 exists in D-Series devices only and is not generated); clocks `refclk0/1`, `i_flux_clk`, `ninit_done` and the serial lanes are shared.

Modes (guide Tbl 26 / Tbl 62: the AXI4-Stream data width `a` and the lane count `b`): `g4x8` PCIe 4.0 x8 (512 bit), `g4x4` PCIe 4.0 x4 (256), `g3x8` PCIe 3.0 x8 (256), `g3x4`
PCIe 3.0 x4 (128). The default port set is the Endpoint with the inline header (the "AXI-ST Sideband Header" parameter off, Tbl 34) and without the optional interfaces of Tbl 33
(control shadow, completion timeout, configuration extension bus, configuration intercept, VirtIO PCI CFG, error interface: all default False); the optional interfaces are
documented and the sideband header generated on request (`gts_sideband_header`).
"""
import json
import os
import sys

G = '813754 2026.08.14'
MODES = ('g4x8', 'g4x4', 'g3x8', 'g3x4')
# mode -> (a: AXI4-Stream data width, b: lanes, PCIe generation)
MODE = {'g4x8': (512, 8, 4), 'g4x4': (256, 4, 4), 'g3x8': (256, 8, 3), 'g3x4': (128, 4, 3)}
R = []
OPT_GROUPS = {'sideband': ('p0_ss_app_st_rx_tuser_hdr', 'p0_ss_app_st_rx_tuser_hvalid', 'p0_app_ss_st_tx_tuser_hdr', 'p0_app_ss_st_tx_tuser_hvalid')}


def row(name, d, w, grp, src, flag='', note=''):
    """w: an int, or 'a' / 'a/8' / 'b' (mode dependent)."""
    R.append(dict(name=name, dir=d, w=w, group=grp, src=src, flag=flag, note=note))


S = f'{G} Tbl 63'
row('refclk0', 'input', 1, 'clock', S, 'I', 'input reference clock (100 MHz +-300 ppm); not read (no PHY)')
row('refclk1', 'input', 1, 'clock', S, 'I', 'second input reference clock; not read')
row('p0_i_syspll_c0_clk', 'input', 1, 'clock', S, '', 'System PLL clock; not read')
row('p0_i_ss_vccl_syspll_locked', 'input', 1, 'clock', S, '', 'System PLL locked; must be 1 before a reset (GT-RS-01)')
row('p0_axi_st_clk', 'input', 1, 'clock', S, '', 'AXI-Stream clock: "Use p0_coreclkout_hip_toapp to drive p0_axi_st_clk"; every AXI-ST signal is sampled on its rising edge')
row('p0_axi_lite_clk', 'input', 1, 'clock', S, 'I', 'AXI4-Lite / FLR clock (100..250 MHz); the model samples those interfaces on p0_axi_st_clk: the application drives both from one clock (gap)')
row('p0_coreclkout_hip_toapp', 'output', 1, 'clock', S, '', 'application clock (PCIe 4.0 x8 200..500 MHz, x4 200..350 MHz; PCIe 3.0 x8 200..350, x4 200..300)')
row('i_flux_clk', 'input', 2, 'clock', S, '', 'from the GTS Reset Sequencer IP o_pma_cu_clk; [1] only in x8 mode of the D-Series; not read')
S = f'{G} Tbl 64'
row('p0_subsystem_cold_rst_n', 'input', 1, 'reset', S, '', 'global reset, active low; held until p0_subsystem_cold_rst_ack_n')
row('p0_subsystem_warm_rst_n', 'input', 1, 'reset', S, '', 'warm reset, active low; held until p0_subsystem_warm_rst_ack_n')
row('p0_subsystem_cold_rst_ack_n', 'output', 1, 'reset', S, '', 'cold reset action completed (asynchronous handshake)')
row('p0_subsystem_warm_rst_ack_n', 'output', 1, 'reset', S, '', 'warm reset action completed (asynchronous handshake)')
row('p0_axi_st_areset_n', 'input', 1, 'reset', S, '', 'resets the AXI-Stream datapath interface; assertion asynchronous, deassertion synchronous to p0_axi_st_clk')
row('p0_axi_lite_areset_n', 'input', 1, 'reset', S, '', 'resets the AXI4-Lite CSR responder interface')
row('p0_subsystem_rst_req', 'input', 1, 'reset', S, '', 'reset entry indication from the user reset control logic; held until p0_subsystem_rst_rdy')
row('p0_subsystem_rst_rdy', 'output', 1, 'reset', S, '', 'ready for the reset entry indication')
row('p0_initiate_warmrst_req', 'output', 1, 'reset', S, '', 'warm reset entry required, to the user reset control logic')
row('p0_initiate_rst_req_rdy', 'input', 1, 'reset', S, '', 'the user reset control logic has accepted the initiation request; after p0_subsystem_rst_rdy')
row('p0_pin_perst_n_i', 'input', 1, 'reset', S, '', 'PERST# input (active low)')
row('p0_pin_perst_n', 'output', 1, 'reset', S, '', 'PERST# indication for the HIP')
row('p0_reset_status_n', 'output', 1, 'reset', S, '', 'low while the HIP is in reset; synchronous to coreclkout_hip')
row('ninit_done', 'input', 1, 'reset', S, '', 'high = the FPGA is not yet fully configured')
S = f'{G} Tbl 67'
row('p0_ss_app_st_rx_tvalid', 'output', 1, 'rx', S)
row('p0_app_ss_st_rx_tready', 'input', 1, 'rx', S)
row('p0_ss_app_st_rx_tdata', 'output', 'a', 'rx', S, '', 'inline header mode: the 32-byte header (Tbl 23) followed by the payload; sideband header mode: the payload only')
row('p0_ss_app_st_rx_tkeep', 'output', 'a/8', 'rx', S, '', 'contiguous; invalid bytes only in the tlast cycle')
row('p0_ss_app_st_rx_tlast', 'output', 1, 'rx', S)
row('p0_app_ss_st_rx_tuser_halt', 'input', 3, 'rx', S, '', 'halt reception of [0] Posted, [1] Non-Posted, [2] Completion TLPs')
row('p0_ss_app_st_rx_tuser_hdr', 'output', 256, 'rx', S, 'sideband', 'sideband header mode only: the 256-bit header (Tbl 23)')
row('p0_ss_app_st_rx_tuser_hvalid', 'output', 1, 'rx', S, 'sideband', 'sideband header mode only')
S = f'{G} Tbl 68'
row('p0_app_ss_st_tx_tvalid', 'input', 1, 'tx', S)
row('p0_ss_app_st_tx_tready', 'output', 1, 'tx', S, '', 'low when the internal FIFO is full: not enough credits, LTSSM not ready, a retry in progress, internally generated TLPs')
row('p0_app_ss_st_tx_tdata', 'input', 'a', 'tx', S)
row('p0_app_ss_st_tx_tkeep', 'input', 'a/8', 'tx', S, '', 'contiguous; invalid bytes only in the tlast cycle')
row('p0_app_ss_st_tx_tlast', 'input', 1, 'tx', S)
row('p0_app_ss_st_tx_tuser_hdr', 'input', 256, 'tx', S, 'sideband', 'sideband header mode only')
row('p0_app_ss_st_tx_tuser_hvalid', 'input', 1, 'tx', S, 'sideband', 'sideband header mode only')
S = f'{G} Tbl 75'
row('p0_ss_app_st_txcrdt_tvalid', 'output', 1, 'credit', S, '', 'the credit limit of tdata has increased')
row('p0_ss_app_st_txcrdt_tdata', 'output', 19, 'credit', S, '', '[15:0] credit limit, [18:16] type: 000 PH 001 NPH 010 CPLH 100 PD 101 NPD 110 CPLD (011, 111 reserved)')
S = f'{G} Tbl 74'
row('p0_ss_app_st_ctrlshadow_tvalid', 'output', 1, 'shadow', S, 'shadow', 'Control Shadow Interface (`gts_control_shadow`, Tbl 33 default False): one cycle when a monitored configuration field changed')
row('p0_ss_app_st_ctrlshadow_tdata', 'output', 40, 'shadow', S, 'shadow', '[2:0] PF, [13:3] VF, [14] VF, [19:15] slot, [20] BME, [21] MSI-X mask, [22] MSI-X enable, [23] MemSpace, [24] ExpRom, [25] TPH, [26] ATS, [27] MSI enable, [28] MSI mask, [29] Extended Tag, [30] 10bit Tag, [31] PTM, [34:32] MPS, [37:35] MRRS, [38] VF Enable, [39] Page Request')
S = f'{G} Tbl 77'
for n, d, w, note in (('awvalid', 'input', 1, ''), ('awready', 'output', 1, ''), ('awaddr', 'input', 20, ''), ('wvalid', 'input', 1, ''), ('wready', 'output', 1, ''), ('wdata', 'input', 32, ''),
                      ('wstrb', 'input', 4, ''), ('bvalid', 'output', 1, ''), ('bready', 'input', 1, ''), ('bresp', 'output', 2, ''), ('arvalid', 'input', 1, ''), ('arready', 'output', 1, ''),
                      ('araddr', 'input', 20, ''), ('rvalid', 'output', 1, ''), ('rready', 'input', 1, ''), ('rdata', 'output', 32, 'Tbl 77 prints rdata[32:0]; a 32-bit read data bus is generated'),
                      ('rresp', 'output', 2, '')):
    nm = ('p0_app_ss_lite_csr_' if d == 'input' else 'p0_ss_app_lite_csr_') + n
    row(nm, d, w, 'csr', S, 'I' if n == 'rdata' else '', note or 'AXI4-Lite Control and Status Register Responder (Tbl 89: PF0 configuration space at 0x8_0000)')
S = f'{G} Tbl 78 / 79'
row('p0_ss_app_st_flrrcvd_tvalid', 'output', 1, 'flr', f'{G} Tbl 78', '', 'EP; a FLR request was received; one clock')
row('p0_ss_app_st_flrrcvd_tdata', 'output', 22, 'flr', f'{G} Tbl 78', '', '[2:0] PF number, [13:3] VF number, [14] VF, [21:15] reserved')
row('p0_app_ss_st_flrcmpl_tvalid', 'input', 1, 'flr', f'{G} Tbl 79', '', 'EP; the application completed a FLR; one clock')
row('p0_app_ss_st_flrcmpl_tdata', 'input', 22, 'flr', f'{G} Tbl 79', '', 'as flrrcvd_tdata')
row('p0_ss_app_st_flrcmpl_tready', 'output', 1, 'flr', f'{G} Tbl 79', '', 'the completion is accepted')
S = f'{G} Tbl 87'
row('p0_ss_app_serr', 'output', 1, 'status', S)
row('p0_ss_app_dlup', 'output', 1, 'status', S)
row('p0_ss_app_linkup', 'output', 1, 'status', S)
row('p0_ss_app_int_status', 'output', 1, 'status', S, '', 'legacy interrupts (Root Port)')
row('p0_ss_app_surprise_down_err', 'output', 1, 'status', S, '', 'asynchronous')
row('p0_ss_app_ltssmstate', 'output', 6, 'status', S, '', '6\'h11 = S_L0')
S = f'{G} Tbl 86'
row('tx_p_out', 'output', 'b', 'serial', S)
row('tx_n_out', 'output', 'b', 'serial', S)
row('rx_p_in', 'input', 'b', 'serial', S)
row('rx_n_in', 'input', 'b', 'serial', S)
# optional interfaces (Tbl 33: all default False): documented only
OPT = (
    ('Completion Timeout Interface (Tbl 76)', (('p0_ss_app_st_cplto_tvalid', 'output', 1), ('p0_ss_app_st_cplto_tdata', 'output', 49))),
    ('Configuration Extension Bus (Tbl 71 / 72)', (('p0_ss_app_st_cebreq_tvalid', 'output', 1), ('p0_app_ss_st_cebreq_tready', 'input', 1), ('p0_ss_app_st_cebreq_tdata', 'output', 66),
                                                  ('p0_app_ss_st_cebresp_tvalid', 'input', 1), ('p0_app_ss_st_cebresp_tdata', 'input', 32))),
    ('Configuration Intercept Interface (Tbl 69 / 70)', (('p0_ss_app_st_ciireq_tvalid', 'output', 1), ('p0_app_ss_st_ciireq_tready', 'input', 1), ('p0_ss_app_st_ciireq_tdata', 'output', 0),
                                                         ('p0_app_ss_st_ciiresp_tvalid', 'input', 1), ('p0_app_ss_st_ciiresp_tdata', 'input', 0))),
    ('Error Interface (Tbl 81)', (('p0_app_ss_st_err_tvalid', 'input', 1), ('p0_app_ss_st_err_tdata', 'input', 32), ('p0_app_ss_st_err_tuser_error', 'input', 0), ('p0_app_ss_st_err_tlast', 'input', 1),
                                  ('p0_ss_app_st_err_tready', 'output', 1))),
    ('TLP Bypass Error Reporting, VF error flags, VirtIO PCI CFG, PTM (Tbl 80, 82 - 85)', ()),
)


def width(w, mode):
    a, b, _ = MODE[mode]
    return {'a': a, 'a/8': a // 8, 'b': b}.get(w, w)


def ports(mode, sideband=False, shadow=False):
    out = []
    for r in R:
        if r['flag'] == 'sideband' and not sideband:
            continue
        if r['flag'] == 'shadow' and not shadow:
            continue
        out.append((r['name'], r['dir'], width(r['w'], mode), r))
    return out


def ports_json():
    return {'doc': '813754', 'version': '2026.08.14', 'modes': {m: [{'name': n, 'dir': d, 'width': w, 'group': r['group'], 'src': r['src'], 'flag': r['flag']}
                                                                   for n, d, w, r in ports(m, True, True)] for m in MODES}}


def gen_ports_md():
    L = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->',
         '# Intel GTS AXI Streaming IP for PCI Express: user-facing ports (Endpoint, port 0)', '',
         'GENERATED by `tools/gts/ports.py --md`; do not edit. Source of truth for the port-exact shell (`tools/gts/gen_shell.py`) and its re-check (`tools/gts/check_ports.py`).', '',
         '**Source document**: Intel/Altera 813754, "GTS AXI Streaming IP for PCI Express User Guide: Agilex 5 and Agilex 3 FPGAs and SoCs", 2026.08.14; local text copy',
         '`/mnt/ssd/carc-models-specs/vendor-new/GTS-AXI-Streaming-IP-for-PCIe-UG-813754.txt` (pdftotext of `/root/hw-specs/vendor/altera-agilex/GTS-AXI-Streaming-IP-for-PCIe-UG-813754.pdf`). Cited by table number.',
         'No vendor model is used: names and widths are the guide\'s, **not** read back from a generated IP; a row whose spelling or width is a choice carries `I`. Rules: `docs/ref/intel_gts_rules.md`.', '',
         '## Modes and variables (Tbl 26, Tbl 62)', '',
         '| mode | PCIe | lanes `b` | AXI4-Stream data width `a` | tkeep | ports in the generated shell |', '|---|---|---|---|---|---|']
    for m in MODES:
        a, b, g = MODE[m]
        L.append(f'| `{m}` | {g}.0 x{b} | {b} | {a} | {a // 8} | {len(ports(m))} |')
    L += ['', 'Port 0 only: the guide has a second port in D-Series devices (`p1_`), not generated. `n` of the guide\'s `p<n>_` is 0.', '',
          '| port | dir | width | group | source | note |', '|---|---|---|---|---|---|']
    for r in R:
        if r['flag'] in ('sideband', 'shadow'):
            continue
        w = r['w'] if isinstance(r['w'], int) else {'a': '`a`', 'a/8': '`a/8`', 'b': '`b`'}[r['w']]
        L.append(f"| `{r['name']}` | {r['dir']} | {w} | {r['group']} | {r['src']} | {('**I** ' if r['flag'] == 'I' else '') + r['note']} |")
    L += ['', '## Sideband header mode (`gts_sideband_header`: "PCIe0/1 AXI-ST Sideband Header", Tbl 34)', '',
          'The header leaves the data stream: `tuser_hdr` / `tuser_hvalid` carry it (RX: output, TX: input) and `tdata` carries the payload only; a TLP without data then has `tkeep` 0 and a `tuser_hvalid` cycle.', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'sideband':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w']} | {r['src']} | {r['note']} |")
    L += ['', '## Control Shadow Interface (`gts_control_shadow`: "Enable PCIe0/PCIe1 Control Shadow Interface", Tbl 33, default False; guide 6.6, Tbl 73 / 74)', '',
          'An update of the monitored configuration fields (Bus Master Enable, MSI / MSI-X enable and mask, Memory Space, Extended Tag, 10-bit Tag, MPS, MRRS, ...) is reported as one `tvalid` cycle with the function number and the new field values; the application keeps its shadow copy from it. The shell drives it for PF 0 (rule GT-SH-01).', '',
          '| port | dir | width | source | note |', '|---|---|---|---|---|']
    for r in R:
        if r['flag'] == 'shadow':
            L.append(f"| `{r['name']}` | {r['dir']} | {r['w']} | {r['src']} | {r['note']} |")
    L += ['', '## Optional interfaces (Tbl 33: every one defaults to False; documented, not generated)', '', '| interface | ports |', '|---|---|']
    for t, ps in OPT:
        L.append(f"| {t} | {', '.join('`%s`%s' % (n, '' if not w else ' [%d]' % w) for n, d, w in ps) or '(see the tables)'} |")
    L += ['', '## AXI4-Stream header format (guide 4.8, Tbl 23 - 25)', '',
          'The PCIe header, the prefix, the function number and the BAR number are one 32-byte header at byte 0 of the first beat of a TLP (a TLP starts a beat: "The rule of header starting on Byte Index 0 constrains the design to send one packet per cycle"), followed by the payload with',
          'its first byte at byte 32; a TLP ends in the beat of its `tlast`, `tkeep` marking the valid bytes of that last beat (contiguous). Header: bytes 15:0 the PCIe header (tdata[127:0], DW0 in [31:0], each DW big endian: Fig. 32 / 34), bits [151:128] Prefix[23:0],',
          '[156:152] Prefix Type, [157] Prefix Present, [162:160] PF Number, [173:163] VF Number, [174] VF Active, [178:175] BAR number (0000..0101 BAR0..5, 0111 expansion ROM), [183:179] Slot number, the rest reserved (Tbl 23). The IP inserts the local BDF in transmitted',
          'requests and completions; for a completion the application supplies the requester ID from the request. Data: "little endian D-word format" (the first payload byte is tdata byte 32 of the first beat).', '']
    return '\n'.join(L) + '\n'


if __name__ == '__main__':
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
    if '--md' in sys.argv:
        open(os.path.join(root, 'docs', 'ref', 'intel_gts_ports.md'), 'w').write(gen_ports_md())
    if '--json' in sys.argv:
        json.dump(ports_json(), open(os.path.join(root, 'docs', 'ref', 'intel_gts_ports.json'), 'w'), indent=1)
    if '--check' in sys.argv:
        md = open(os.path.join(root, 'docs', 'ref', 'intel_gts_ports.md')).read()
        if md != gen_ports_md():
            raise SystemExit('intel_gts_ports.md is stale: run tools/gts/ports.py --md')
    print('ports: ' + ' '.join(f'{m} {len(ports(m))}' for m in MODES))
