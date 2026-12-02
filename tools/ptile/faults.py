#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the P-tile reference applications: each entry is a value of the FAULT parameter of rtl/ptile_ref (binary tag x8) or
rtl/ptile_ref_sr (the other tags) that makes the application break one rule of docs/ref/intel_ptile_rules.md; a run with it must end with
`PTILE-CHK <rule>` (never a timeout).
Usage: faults.py --list | --id <name> | --rule <name> | --args <name> | --host <name> | --tag <name> | --port <name>"""
import sys

# name: (FAULT value, rule, extra run plusargs, host program, binary tag[, port the fault is in])
# binary tags: x8 = samples/ptile_x8.json with rtl/ptile_ref; sr8 = samples/ptile_x8_sriov.json (2 PFs, 4 + 2 VFs) with rtl/ptile_ref_sr, cii8 = the same with the CII, mp2x8 = the 2x8 sample (endpoints), mp4x4 = the 4x4 sample (Root Ports, rtl/ptile_rp_ref)
FAULTS = {
    'extra-data-cycle': (1, 'PT-FR-07', '', 'dma_e2e', 'x8'),
    'valid-not-ready': (2, 'PT-RD-01', '+PTILE_TX_STALL=9,4', 'dma_e2e', 'x8'),
    'gap-in-tlp': (3, 'PT-RD-02', '', 'dma_e2e', 'x8'),
    'over-mps': (4, 'PT-ID-03', '', 'dma_e2e', 'x8'),
    'tag-reuse': (5, 'PT-ID-02', '', 'dma_e2e', 'x8'),
    'bad-function': (9, 'PT-ID-01', '', 'dma_e2e', 'x8'),
    'short-intx': (11, 'PT-IN-01', '', 'ptile_intx', 'x8'),
    'intx-with-msi': (12, 'PT-IN-02', '', 'dma_e2e', 'x8'),
    'msi-vector-beyond-mme': (13, 'PT-IN-04', '', 'dma_e2e', 'x8'),
    'flr-completed-held': (14, 'PT-FL-03', '', 'flr_only', 'x8'),
    'tag10-not-enabled': (16, 'PT-ID-06', '', 'dma_e2e', 'x8'),
    'bad-prefix': (17, 'PT-FR-08', '+PTILE_PREFIX=2', 'dma_e2e', 'x8'),
    'msi-while-disabled': (15, 'PT-IN-02', '', 'ptile_msi_off', 'x8'),
    # SR-IOV (the reference application sends as, or answers for, a VF it should not)
    'vf-out-of-range': (20, 'PT-VF-01', '', 'ptile_sriov', 'sr8'),
    'vf-not-enabled': (21, 'PT-VF-02', '', 'ptile_sriov', 'sr8'),
    'vf-flr-never-completed': (22, 'PT-FL-06', '+PTILE_FLR_LIMIT=6000', 'ptile_vf_flr', 'sr8'),
    'vf-flr-wrong-vf': (23, 'PT-FL-07', '', 'ptile_vf_flr', 'sr8'),
    # configuration intercept interface (samples/ptile_x8_cii.json with rtl/ptile_ref_sr, CII = 1)
    'cii-halt-stuck': (30, 'PT-CI-04', '+PTILE_CII_HALT_LIMIT=3000', 'ptile_cii', 'cii8'),
    'cii-override-without-request': (31, 'PT-CI-05', '', 'ptile_cii', 'cii8'),
    # bifurcation: the fault is injected in the application of one port (+PTILE_FAULT_PORT), the run must end in THAT port's checker
    'port1-valid-not-ready': (2, 'PT-RD-01', '+PTILE_TX_STALL=9,4 +PTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8', 1),
    'port1-10bit-tag': (16, 'PT-MP-01', '+PTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8', 1),
    # the 4x4 mode is Root Port mode: the faults are those of the root port application (rtl/ptile_rp_ref), each in one port
    'port2-over-mps': (4, 'PT-ID-03', '+PTILE_FAULT_PORT=2', 'rp', 'mp4x4', 2),
    'port3-tag-reuse': (5, 'PT-ID-02', '+PTILE_FAULT_PORT=3', 'rp', 'mp4x4', 3),
    'rp-id-field-nonzero': (40, 'PT-RP-01', '+PTILE_FAULT_PORT=1', 'rp', 'mp4x4', 1),
    'rp-config-wrong-bus': (41, 'PT-RP-02', '+PTILE_FAULT_PORT=0', 'rp', 'mp4x4', 0),
    'rp-memory-outside-window': (42, 'PT-RP-03', '+PTILE_FAULT_PORT=2', 'rp', 'mp4x4', 2),
    # the x16 Root Port (Configuration Mode 0, two segments: rtl/ptile_rp_ref_x16; xrp16 = samples/ptile_x16_rp.json, xrphp16 = samples/ptile_x16_rp_hp.json with the hot plug and byte parity ports)
    'x16rp-valid-not-ready': (48, 'PT-RD-01', '+PTILE_TX_STALL=80,40', 'rp', 'xrp16'),
    'x16rp-over-mps': (4, 'PT-ID-03', '', 'rp', 'xrp16'),
    'x16rp-tx-without-credits': (47, 'PT-CR-05', '+PTILE_PARTNER_CREDITS=small', 'rp', 'xrp16'),   # (a link partner with a tiny receive buffer: the guide's Endpoint credits are never exhausted by a run)
    'x16rp-hot-plug-unserviced': (45, 'PT-HP-01', '', 'rp', 'xrphp16'),
    'x16rp-aer-unserviced': (46, 'PT-AE-01', '', 'rp', 'xrphp16'),
    'x16rp-parity': (0, 'PT-PA-01', '+PTILE_PAR_FAULT', 'rp', 'xrphp16'),
    # the 4x4 Root Ports with hot plug and byte parity (samples/ptile_4x4_hp.json): the fault is in one port and the run ends in that port's checker
    'port2-tx-without-credits': (47, 'PT-CR-05', '+PTILE_FAULT_PORT=2 +PTILE_PARTNER_CREDITS=small', 'rp', 'mp4x4hp', 2),
    'port2-parity': (0, 'PT-PA-01', '+PTILE_PAR_FAULT +PTILE_PAR_FAULT_PORT=2', 'rp', 'mp4x4hp', 2),
    # rx_par_err_o: one data bit of the first RX TLP with data is corrupted after the parity was generated, the IP's check at the input of its RX buffer fires (PT-PA-02)
    'x16rp-rx-parity': (0, 'PT-PA-02', '+PTILE_RX_PAR_FAULT', 'rp', 'xrphp16', 0),
    'port1-rx-parity': (0, 'PT-PA-02', '+PTILE_RX_PAR_FAULT +PTILE_RX_PAR_FAULT_PORT=1', 'rp', 'mp4x4hp', 1),
    'port3-rx-parity': (0, 'PT-PA-02', '+PTILE_RX_PAR_FAULT +PTILE_RX_PAR_FAULT_PORT=3', 'rp', 'mp4x4hp', 3),
}

# TLP Bypass (guide 3.3; samples/ptile_x16_bp_up.json = bpx16u, ptile_2x8_bp_ud.json = bp2x8ud (port 0 Upstream, port 1 Downstream), ptile_4x4_bp_dn.json = bp4x4dn): the Upstream
# application never completes its first Configuration write (PT-BP-01, FAULT 60 of rtl/ptile_up_ref); a Downstream application sends without the credits
FAULTS['bp-up-cfg-write-not-completed'] = (60, 'PT-BP-01', '', 'up', 'bpx16u', 0)
FAULTS['bp-mixed-port0-up-cfg-write-not-completed'] = (60, 'PT-BP-01', '+PTILE_FAULT_PORT=0', 'up', 'bp2x8ud', 0)
FAULTS['bp-4x4-port3-dn-tx-without-credits'] = (47, 'PT-CR-05', '+PTILE_FAULT_PORT=3 +PTILE_PARTNER_CREDITS=small', 'rp', 'bp4x4dn', 3)

# the four Root Ports of samples/ptile_4x4_hp.json: the hot plug event / AER root error that is never serviced, in every port (the run ends in the checker of THAT port,
# after the other ports have printed their PASS verdicts: run_all.sh's expectation is per port)
for _k in range(4):
    FAULTS[f'port{_k}-hot-plug-unserviced'] = (45, 'PT-HP-01', f'+PTILE_FAULT_PORT={_k}', 'rp', 'mp4x4hp', _k)
    FAULTS[f'port{_k}-aer-unserviced'] = (46, 'PT-AE-01', f'+PTILE_FAULT_PORT={_k}', 'rp', 'mp4x4hp', _k)

if __name__ == '__main__':
    a = sys.argv[1:]
    if a == ['--list']:
        print('\n'.join(FAULTS))
    elif len(a) == 2 and a[1] in FAULTS and a[0] in ('--id', '--rule', '--args', '--host', '--tag', '--port'):
        f = FAULTS[a[1]]
        print({'--id': f[0], '--rule': f[1], '--args': f'+PTILE_FAULT={f[0]} {f[2]}'.strip(), '--host': f[3], '--tag': f[4], '--port': f[5] if len(f) > 5 else 0}[a[0]])
    else:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
