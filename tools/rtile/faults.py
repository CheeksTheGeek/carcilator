#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the R-tile reference applications: each entry is a value of the FAULT parameter of rtl/rtile_ref (binary tag x16w) or of the function-aware
rtl/rtile_ref_sr (the other tags) that makes the application break one rule of docs/ref/intel_rtile_rules.md; a run with it must end with `RTILE-CHK <rule>`
(never a timeout). rtile_ref_sr has two fault inputs: its own interface faults (+RTILE_FAULT) and those of the device inside it (rtl/ptile_ref_sr,
+PTILE_FAULT, +PTILE_FAULT_PORT, +PTILE_FAULT_CTX).
Usage: faults.py --list | --id <name> | --rule <name> | --args <name> | --host <name> | --tag <name> | --port <name>"""
import sys

# name: (FAULT value, rule, extra run plusargs, host program, binary tag[, port the fault is in[, plusarg the value goes to]])
# binary tags: x16w = samples/rtile_x16w.json with rtl/rtile_ref; sr8 = samples/rtile_x8_sriov.json (2 PFs, 4 + 2 VFs) with rtl/rtile_ref_sr; cii8 = the same with the CII;
# mp2x8 / mp4x4 = the bifurcated samples (rtl/rtile_ref_sr per port); rp8 / rp16w / mprp4x4: Root Port mode (below)
FAULTS = {
    'extra-data-cycle': (1, 'RT-FR-06', '', 'dma_e2e', 'x16w'),
    'valid-not-ready': (2, 'RT-RD-01', '+RTILE_TX_STALL=80,40', 'dma_e2e', 'x16w'),
    'gap-in-tlp': (3, 'RT-FR-10', '', 'dma_e2e', 'x16w'),
    'over-mps': (4, 'RT-ID-03', '', 'dma_e2e', 'x16w'),
    'tag-reuse': (5, 'RT-ID-02', '', 'dma_e2e', 'x16w'),
    'bad-function': (9, 'RT-ID-01', '', 'dma_e2e', 'x16w'),
    'short-intx': (11, 'RT-IN-01', '', 'ptile_intx', 'x16w'),
    'intx-with-msi': (12, 'RT-IN-02', '', 'dma_e2e', 'x16w'),
    'msi-vector-beyond-mme': (13, 'RT-IN-04', '', 'dma_e2e', 'x16w'),
    'flr-completed-held': (14, 'RT-FL-03', '', 'flr_only', 'x16w'),
    'msi-while-disabled': (15, 'RT-IN-05', '', 'ptile_msi_off', 'x16w'),
    'tag10-not-enabled': (16, 'RT-ID-04', '', 'dma_e2e', 'x16w'),
    'bad-prefix': (17, 'RT-FR-05', '+RTILE_PREFIX=2', 'dma_e2e', 'x16w'),
    'rx-ready-low': (18, 'RT-RD-03', '', 'dma_e2e', 'x16w'),
    'hvalid-not-sop': (20, 'RT-FR-04', '', 'dma_e2e', 'x16w'),
    'reconfig-dropped': (24, 'RT-RC-01', '', 'dma_e2e', 'x16w'),
    'reconfig-pipelined': (25, 'RT-RC-02', '', 'dma_e2e', 'x16w'),
    'rx-update-before-ack': (26, 'RT-CR-02', '', 'dma_e2e', 'x16w'),
    'rx-init-drops-early': (27, 'RT-CR-03', '', 'dma_e2e', 'x16w'),
    # SR-IOV (the device inside rtile_ref_sr sends as, or answers for, a VF it should not: its fault numbers, +PTILE_FAULT)
    'vf-out-of-range': (20, 'RT-VF-01', '', 'ptile_sriov', 'sr8', 0, 'PTILE_FAULT'),
    'vf-not-enabled': (21, 'RT-VF-02', '', 'ptile_sriov', 'sr8', 0, 'PTILE_FAULT'),
    'vf-flr-never-completed': (22, 'RT-FL-06', '+RTILE_FLR_LIMIT=6000', 'ptile_vf_flr', 'sr8', 0, 'PTILE_FAULT'),
    'vf-flr-wrong-vf': (23, 'RT-FL-07', '', 'ptile_vf_flr', 'sr8', 0, 'PTILE_FAULT'),
    # PF INTx of PFs beyond PF0 (app_int_i[1] dropped before app_int_ready_o)
    'pf1-short-intx': (44, 'RT-IN-01', '', 'ptile_intx_pf', 'sr8', 0, 'PTILE_FAULT'),
    # function counts at scale: the VF FLR answered for the wrong VF on the 8 PF / 240 VF configuration
    'scale-vf-flr-wrong-vf': (23, 'RT-FL-07', '', 'ptile_sriov_scale', 'sr8x', 0, 'PTILE_FAULT'),
    # 2048 VFs: the VF FLR answered for the wrong VF, the VF being PF 0's VF 248 (function offset 256, on the bus after the captured one)
    'max-vf-flr-wrong-vf-above-255': (23, 'RT-FL-07', '', 'ptile_sriov_max', 'sr2k', 0, 'PTILE_FAULT'),
    # the R-tile's interface faults in the function-aware application
    'sr-reconfig-pipelined': (25, 'RT-RC-02', '', 'ptile_sriov', 'sr8', 0, 'RTILE_FAULT'),
    'sr-reconfig-dropped': (24, 'RT-RC-01', '', 'ptile_sriov', 'sr8', 0, 'RTILE_FAULT'),
    'sr-gap-in-tlp': (3, 'RT-FR-10', '', 'ptile_sriov', 'sr8', 0, 'RTILE_FAULT'),
    'sr-rx-update-before-ack': (26, 'RT-CR-02', '', 'ptile_sriov', 'sr8', 0, 'RTILE_FAULT'),
    'sr-rx-init-drops-early': (27, 'RT-CR-03', '', 'ptile_sriov', 'sr8', 0, 'RTILE_FAULT'),
    # configuration intercept interface (samples/rtile_x8_cii.json with rtl/rtile_ref_sr, CII = 1)
    'cii-halt-stuck': (30, 'RT-CI-04', '+RTILE_CII_HALT_LIMIT=3000', 'ptile_cii', 'cii8', 0, 'PTILE_FAULT'),
    'cii-override-without-request': (31, 'RT-CI-05', '', 'ptile_cii', 'cii8', 0, 'PTILE_FAULT'),
    # bifurcation: the fault is injected in the application of one port (+PTILE_FAULT_PORT / +RTILE_FAULT_PORT), the run must end in THAT port's checker
    'port1-valid-not-ready': (2, 'RT-RD-01', '+RTILE_TX_STALL=80,40 +RTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8', 1, 'RTILE_FAULT'),
    'port1-over-mps': (4, 'RT-ID-03', '+PTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8', 1, 'PTILE_FAULT'),
    'port2-tag-reuse': (5, 'RT-ID-02', '+PTILE_FAULT_PORT=2', 'dma_e2e', 'mp4x4', 2, 'PTILE_FAULT'),
    'port3-bad-function': (9, 'RT-ID-01', '+PTILE_FAULT_PORT=3', 'dma_e2e', 'mp4x4', 3, 'PTILE_FAULT'),
    # double-width bifurcated modes: a TLP started in segment 1 where Tbl 60 does not allow it (RTILE_FAULT 29), in port 1 of the 2x8w and 4x4w
    'port1-st1-start-2x8w': (29, 'RT-FR-11', '+RTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8w', 1, 'RTILE_FAULT'),
    'port2-st1-start-4x4w': (29, 'RT-FR-11', '+RTILE_FAULT_PORT=2', 'dma_e2e', 'mp4x4w', 2, 'RTILE_FAULT'),
    # Root Port mode (rtl/rtile_rp_ref around rtl/ptile_rp_ref; rp8 / rp16w = samples/rtile_x8_rp.json / rtile_x16w_rp.json, mprp4x4 = samples/rtile_4x4_rp.json, four Root Ports): the
    # root port's own faults (+PTILE_FAULT) and the interface's (+RTILE_FAULT); no host program (the verdict is the device's), a fault of port <n> ends in the checker of port <n>
    # PTM and parity (generated test logic of the testbench): ptm_manual_update_i held for three cycles, a wrong TX header parity bit (RTILE_FAULT value 0 = the applications are correct)
    'ptm-manual-update-held': (0, 'RT-PT-01', '+RTILE_PTM_FAULT', 'dma_e2e', 'ptm16', 0, 'RTILE_FAULT'),
    'par-wrong-tx-parity': (0, 'RT-PA-01', '+RTILE_PAR_FAULT', 'dma_e2e', 'ptm16', 0, 'RTILE_FAULT'),
    'par-wrong-tx-parity-port2': (0, 'RT-PA-01', '+RTILE_PAR_FAULT +RTILE_PAR_FAULT_PORT=2 +PORT1_PCIE4_HOST=dma_e2e +PORT2_PCIE4_HOST=dma_e2e +PORT3_PCIE4_HOST=dma_e2e', 'dma_e2e', 'par4x4', 2, 'RTILE_FAULT'),
    # the parity sources of the error status register 0x1319 (guide 4.3.1.3): bit 2 rx_parity_err (one data bit of the first RX TLP with data corrupted after the parity was generated:
    # the IP's own check fires, RT-PA-02), bit 6 tx_parity_err at the back end of the datapath (RT-PA-03); each in the port the _PORT plusarg names
    'par-rx-parity-port0': (0, 'RT-PA-02', '+RTILE_RX_PAR_FAULT +RTILE_RX_PAR_FAULT_PORT=0', 'dma_e2e', 'ptm16', 0, 'RTILE_FAULT'),
    'par-rx-parity-port1': (0, 'RT-PA-02', '+RTILE_RX_PAR_FAULT +RTILE_RX_PAR_FAULT_PORT=1 +PORT1_PCIE4_HOST=dma_e2e +PORT2_PCIE4_HOST=dma_e2e +PORT3_PCIE4_HOST=dma_e2e', 'dma_e2e', 'par4x4', 1, 'RTILE_FAULT'),
    'par-tx-backend-port3': (0, 'RT-PA-03', '+RTILE_TX_PAR_FAULT +RTILE_TX_PAR_FAULT_PORT=3 +PORT1_PCIE4_HOST=dma_e2e +PORT2_PCIE4_HOST=dma_e2e +PORT3_PCIE4_HOST=dma_e2e', 'dma_e2e', 'par4x4', 3, 'RTILE_FAULT'),
    'par-tx-backend-port0': (0, 'RT-PA-03', '+RTILE_TX_PAR_FAULT +RTILE_TX_PAR_FAULT_PORT=0', 'dma_e2e', 'ptm16', 0, 'RTILE_FAULT'),
    # Root Port: hot plug and AER events that are never serviced (the checker's watchdog on irq_status_o), a TX TLP without credits (the finite TX credits of the Root Port IP)
    'rp-hotplug-not-serviced': (45, 'RT-HP-01', '', 'rp', 'rphp8', 0, 'PTILE_FAULT'),
    'rp-aer-not-serviced': (46, 'RT-AE-01', '', 'rp', 'rphp8', 0, 'PTILE_FAULT'),
    'rp-tx-without-credits': (28, 'RT-CR-10', '+RTILE_PARTNER_CREDITS=small', 'rp', 'rp8', 0, 'RTILE_FAULT'),   # (a link partner with a tiny receive buffer: the guide's Endpoint credits are never exhausted by a run)
    # Root Port: the Slot Control hot plug command that is never completed, an uncorrectable error nobody services, PME_Turn_Off held / repeated, the hot reset request held, a TLP while the link is down
    'rp-ue-not-serviced': (49, 'RT-AE-01', '', 'rp', 'rphp8', 0, 'PTILE_FAULT'),
    'rp-slot-command-not-completed': (50, 'RT-HP-02', '', 'rp', 'rphp8', 0, 'PTILE_FAULT'),
    'rp-turnoff-held': (51, 'RT-PM-01', '', 'rp', 'rp8', 0, 'PTILE_FAULT'),
    'rp-turnoff-twice': (52, 'RT-PM-02', '', 'rp', 'rp8', 0, 'PTILE_FAULT'),
    'rp-hot-reset-held': (53, 'RT-RS-01', '', 'rp', 'rp8', 0, 'PTILE_FAULT'),
    'rp-tlp-during-hot-reset': (54, 'RT-RS-02', '+RTILE_FAULT=54', 'rp', 'rp8', 0, 'PTILE_FAULT'),
    # PTM: a manual update request before software enabled PTM (the PTM Control register)
    'ptm-update-before-enable': (0, 'RT-PT-02', '+RTILE_PTM_EARLY', 'dma_e2e', 'ptm16', 0, 'RTILE_FAULT'),
    'rp-id-field-nonzero': (40, 'RT-RP-01', '+PTILE_FAULT_PORT=1', 'rp', 'mprp4x4', 1, 'PTILE_FAULT'),
    'rp-config-wrong-bus': (41, 'RT-RP-02', '+PTILE_FAULT_PORT=0', 'rp', 'mprp4x4', 0, 'PTILE_FAULT'),
    'rp-memory-outside-window': (42, 'RT-RP-03', '+PTILE_FAULT_PORT=2', 'rp', 'mprp4x4', 2, 'PTILE_FAULT'),
    'rp-port2-over-mps': (4, 'RT-ID-03', '+PTILE_FAULT_PORT=2', 'rp', 'mprp4x4', 2, 'PTILE_FAULT'),
    'rp-port3-tag-reuse': (5, 'RT-ID-02', '+PTILE_FAULT_PORT=3', 'rp', 'mprp4x4', 3, 'PTILE_FAULT'),
    'rp-hip-write-dropped': (43, 'RT-RC-04', '', 'rp', 'rp8', 0, 'RTILE_FAULT'),
    'rp-valid-not-ready': (2, 'RT-RD-01', '+RTILE_TX_STALL=80,40', 'rp', 'rp8', 0, 'RTILE_FAULT'),
    'rp-gap-in-tlp': (3, 'RT-FR-10', '', 'rp', 'rp16w', 0, 'RTILE_FAULT'),
    'rp-rx-update-before-ack': (26, 'RT-CR-02', '', 'rp', 'rp8', 0, 'RTILE_FAULT'),
    'rp-rx-init-drops-early': (27, 'RT-CR-03', '', 'rp', 'rp16w', 0, 'RTILE_FAULT'),
}

# TL Bypass (guide 3.3; samples/rtile_x16_bp_up.json = bpup16, rtile_2x8_bp_ud.json = bp2x8ud (port 0 Upstream, port 1 Downstream), rtile_4x4_bp_up.json = bp4x4up): the
# Upstream application never completes its first Configuration write (RT-BP-01, FAULT 60 of rtl/ptile_up_ref); a Downstream application of a mixed-role IP sends without credits
FAULTS['bp-up-cfg-write-not-completed'] = (60, 'RT-BP-01', '', 'up', 'bpup16', 0, 'RTILE_FAULT')
FAULTS['bp-mixed-port0-up-cfg-write-not-completed'] = (60, 'RT-BP-01', '+RTILE_FAULT_PORT=0', 'up', 'bp2x8ud', 0, 'RTILE_FAULT')
FAULTS['bp-4x4-port3-up-cfg-write-not-completed'] = (60, 'RT-BP-01', '+RTILE_FAULT_PORT=3', 'up', 'bp4x4up', 3, 'RTILE_FAULT')
FAULTS['bp-mixed-port1-dn-tx-without-credits'] = (28, 'RT-CR-10', '+RTILE_FAULT_PORT=1 +RTILE_PARTNER_CREDITS=small', 'rp', 'bp2x8ud', 1, 'RTILE_FAULT')
FAULTS['bp-dn16-tx-without-credits'] = (28, 'RT-CR-10', '+RTILE_PARTNER_CREDITS=small', 'rp', 'bpdn16w', 0, 'RTILE_FAULT')

# the write-back flow of the Upstream application (rtl/ptile_up_ref, Tbl 45): the first write to the Power Management Control register is never written back (61: RT-BP-08, with the
# checker's bound shortened to 400 cycles: the run is not long enough for the default 5000), the Power State is written back before the Completion of the write that set it (62: RT-BP-09)
FAULTS['bp-up-pmcsr-not-written-back'] = (61, 'RT-BP-08', '+RTILE_WB_LIMIT=400', 'up', 'bpup16', 0, 'RTILE_FAULT')
FAULTS['bp-up-d3hot-before-completion'] = (62, 'RT-BP-09', '', 'up', 'bpup16', 0, 'RTILE_FAULT')
FAULTS['bp-mixed-port0-up-pmcsr-not-written-back'] = (61, 'RT-BP-08', '+RTILE_WB_LIMIT=400 +RTILE_FAULT_PORT=0', 'rp', 'bp2x8ud', 0, 'RTILE_FAULT')
FAULTS['bp-4x4-port1-up-d3hot-before-completion'] = (62, 'RT-BP-09', '+RTILE_FAULT_PORT=1', 'up', 'bp4x4up', 1, 'RTILE_FAULT')
FAULTS['bp-4x4-port3-up-pmcsr-not-written-back'] = (61, 'RT-BP-08', '+RTILE_WB_LIMIT=400 +RTILE_FAULT_PORT=3', 'up', 'bp4x4up', 3, 'RTILE_FAULT')

# the receive filter of TL Bypass (Appendix D, serr_out_o, Strip ECRC: crates/ptile-carc/src/bpf.rs `FAULTS`): the shell's filter deviates in one way (+RTILE_BP_FAULT=<n>, of port <k> with
# +RTILE_BP_FAULT_PORT=<k>) and the checker, which recomputes the decision from what arrived, names the rule. The Strip ECRC faults (5, 7) run on the samples with strip_ecrc (the `...s` tags),
# fault 6 (the digest removed although Strip ECRC is off) and the others on the samples without.
BPF = {1: ('undefined-type-forwarded', 'RT-BP-02', False), 2: ('poisoned-dropped', 'RT-BP-03', False), 3: ('malformed-unreported', 'RT-BP-04', False), 4: ('enable-ignored', 'RT-BP-05', False),
       5: ('digest-kept', 'RT-BP-06', True), 6: ('digest-removed', 'RT-BP-07', False), 7: ('ecrc-unreported', 'RT-BP-04', True), 8: ('spurious-serr', 'RT-BP-05', False)}
for _n, (_name, _rule, _strip) in BPF.items():
    FAULTS[f'bpf-up-{_name}'] = (0, _rule, f'+RTILE_BP_FAULT={_n}', 'up', 'bpup16s' if _strip else 'bpup16', 0)
    FAULTS[f'bpf-dn-{_name}'] = (0, _rule, f'+RTILE_BP_FAULT={_n}', 'rp', 'bpdn16ws' if _strip else 'bpdn16w', 0)
# in every port of the bifurcated IPs: (tag, host, ports -> fault numbers)
for _tag, _host, _tag_s, _plan in (('bp4x4up', 'up', 'bp4x4ups', {0: 1, 1: 2, 2: 3, 3: 6}), ('bp4x4dn', 'rp', 'bp4x4dns', {0: 4, 1: 8, 2: 1, 3: 2}), ('bp2x8ud', 'rp', 'bp2x8uds', {0: 1, 1: 2})):
    for _k, _n in _plan.items():
        FAULTS[f'bpf-{_tag}-port{_k}-{BPF[_n][0]}'] = (0, BPF[_n][1], f'+RTILE_BP_FAULT={_n} +RTILE_BP_FAULT_PORT={_k}', _host, _tag, _k)
for _tag, _host, _plan in (('bp4x4ups', 'up', {0: 5, 1: 7}), ('bp4x4dns', 'rp', {2: 5, 3: 7}), ('bp2x8uds', 'rp', {0: 7, 1: 5})):
    for _k, _n in _plan.items():
        FAULTS[f'bpf-{_tag}-port{_k}-{BPF[_n][0]}'] = (0, BPF[_n][1], f'+RTILE_BP_FAULT={_n} +RTILE_BP_FAULT_PORT={_k}', _host, _tag, _k)

# the four Root Ports of samples/rtile_4x4_rp_hp.json (hot plug interface + parity ports on every port): every hot plug / AER fault in every port; the run ends in the checker of THAT port
for _k in range(4):
    FAULTS[f'rp4-port{_k}-hotplug-not-serviced'] = (45, 'RT-HP-01', f'+PTILE_FAULT_PORT={_k}', 'rp', 'mprphp4x4', _k, 'PTILE_FAULT')
    FAULTS[f'rp4-port{_k}-aer-not-serviced'] = (46, 'RT-AE-01', f'+PTILE_FAULT_PORT={_k}', 'rp', 'mprphp4x4', _k, 'PTILE_FAULT')
    FAULTS[f'rp4-port{_k}-ue-not-serviced'] = (49, 'RT-AE-01', f'+PTILE_FAULT_PORT={_k}', 'rp', 'mprphp4x4', _k, 'PTILE_FAULT')
    FAULTS[f'rp4-port{_k}-slot-command-not-completed'] = (50, 'RT-HP-02', f'+PTILE_FAULT_PORT={_k}', 'rp', 'mprphp4x4', _k, 'PTILE_FAULT')

if __name__ == '__main__':
    a = sys.argv[1:]
    if a == ['--list']:
        print('\n'.join(FAULTS))
    elif len(a) == 2 and a[1] in FAULTS and a[0] in ('--id', '--rule', '--args', '--host', '--tag', '--port'):
        f = FAULTS[a[1]]
        var = f[6] if len(f) > 6 else 'RTILE_FAULT'
        print({'--id': f[0], '--rule': f[1], '--args': f'+{var}={f[0]} {f[2]}'.strip(), '--host': f[3], '--tag': f[4], '--port': f[5] if len(f) > 5 else 0}[a[0]])
    else:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
