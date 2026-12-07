#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the F-tile reference applications: each entry is a value of the FAULT parameter of rtl/ftile_ref (binary tag x8) or
rtl/ftile_ref_sr (the other tags) that makes the application break one rule of docs/ref/intel_ftile_rules.md; a run with it must end with
`FTILE-CHK <rule>` (never a timeout).
Usage: faults.py --list | --id <name> | --rule <name> | --args <name> | --host <name> | --tag <name> | --port <name>"""
import sys

# name: (FAULT value, rule, extra run plusargs, host program, binary tag[, port the fault is in])
# binary tags: x8 = samples/ftile_x8.json with rtl/ftile_ref; sr8 = samples/ftile_x8_sriov.json (2 PFs, 4 + 2 VFs) with rtl/ftile_ref_sr, cii8 = the same with the CII, mp2x8 = the 2x8 sample (endpoints), mp4x4 = the 4x4 sample (Root Ports, rtl/ftile_rp_ref)
FAULTS = {
    'extra-data-cycle': (1, 'FT-FR-07', '', 'dma_e2e', 'x8'),
    'valid-not-ready': (2, 'FT-RD-01', '+FTILE_TX_STALL=9,4', 'dma_e2e', 'x8'),
    'gap-in-tlp': (3, 'FT-RD-02', '', 'dma_e2e', 'x8'),
    'over-mps': (4, 'FT-ID-03', '', 'dma_e2e', 'x8'),
    'tag-reuse': (5, 'FT-ID-02', '', 'dma_e2e', 'x8'),
    'bad-function': (9, 'FT-ID-01', '', 'dma_e2e', 'x8'),
    'short-intx': (11, 'FT-IN-01', '', 'ptile_intx', 'x8'),
    'intx-with-msi': (12, 'FT-IN-02', '', 'dma_e2e', 'x8'),
    'msi-vector-beyond-mme': (13, 'FT-IN-04', '', 'dma_e2e', 'x8'),
    'flr-completed-held': (14, 'FT-FL-03', '', 'flr_only', 'x8'),
    'tag10-not-enabled': (16, 'FT-ID-06', '', 'dma_e2e', 'x8'),
    'bad-prefix': (17, 'FT-FR-08', '+FTILE_PREFIX=2', 'dma_e2e', 'x8'),
    'msi-while-disabled': (15, 'FT-IN-02', '', 'ptile_msi_off', 'x8'),
    # SR-IOV (the reference application sends as, or answers for, a VF it should not)
    'vf-out-of-range': (20, 'FT-VF-01', '', 'ptile_sriov', 'sr8'),
    'vf-not-enabled': (21, 'FT-VF-02', '', 'ptile_sriov', 'sr8'),
    'vf-flr-never-completed': (22, 'FT-FL-06', '+FTILE_FLR_LIMIT=6000', 'ptile_vf_flr', 'sr8'),
    'vf-flr-wrong-vf': (23, 'FT-FL-07', '', 'ptile_vf_flr', 'sr8'),
    # configuration intercept interface (samples/ftile_x8_cii.json with rtl/ftile_ref_sr, CII = 1)
    'cii-halt-stuck': (30, 'FT-CI-04', '+FTILE_CII_HALT_LIMIT=3000', 'ptile_cii', 'cii8'),
    'cii-override-without-request': (31, 'FT-CI-05', '', 'ptile_cii', 'cii8'),
    # bifurcation: the fault is injected in the application of one port (+FTILE_FAULT_PORT), the run must end in THAT port's checker
    'port1-valid-not-ready': (2, 'FT-RD-01', '+FTILE_TX_STALL=9,4 +FTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8', 1),
    'port1-10bit-tag': (16, 'FT-MP-01', '+FTILE_FAULT_PORT=1', 'dma_e2e', 'mp2x8', 1),
    # the 4x4 mode is Root Port mode: the faults are those of the root port application (rtl/ftile_rp_ref), each in one port
    'port2-over-mps': (4, 'FT-ID-03', '+FTILE_FAULT_PORT=2', 'rp', 'mp4x4', 2),
    'port3-tag-reuse': (5, 'FT-ID-02', '+FTILE_FAULT_PORT=3', 'rp', 'mp4x4', 3),
    'rp-id-field-nonzero': (40, 'FT-RP-01', '+FTILE_FAULT_PORT=1', 'rp', 'mp4x4', 1),
    'rp-config-wrong-bus': (41, 'FT-RP-02', '+FTILE_FAULT_PORT=0', 'rp', 'mp4x4', 0),
    'rp-memory-outside-window': (42, 'FT-RP-03', '+FTILE_FAULT_PORT=2', 'rp', 'mp4x4', 2),
    # the x16 Root Port (Configuration Mode 0, two segments: rtl/ftile_rp_ref_x16; xrp16 = samples/ftile_x16_rp.json, xrphp16 = samples/ftile_x16_rp_hp.json with the hot plug and byte parity ports)
    'x16rp-valid-not-ready': (48, 'FT-RD-01', '+FTILE_TX_STALL=80,40', 'rp', 'xrp16'),
    'x16rp-over-mps': (4, 'FT-ID-03', '', 'rp', 'xrp16'),
    'x16rp-tx-without-credits': (47, 'FT-CR-05', '+FTILE_PARTNER_CREDITS=small', 'rp', 'xrp16'),   # (a link partner with a tiny receive buffer: the guide's Endpoint credits are never exhausted by a run)
    'x16rp-hot-plug-unserviced': (45, 'FT-HP-01', '', 'rp', 'xrphp16'),
    'x16rp-aer-unserviced': (46, 'FT-AE-01', '', 'rp', 'xrphp16'),
    'x16rp-parity': (0, 'FT-PA-01', '+FTILE_PAR_FAULT', 'rp', 'xrphp16'),
    # the 4x4 Root Ports with hot plug and byte parity (samples/ftile_4x4_hp.json): the fault is in one port and the run ends in that port's checker
    'port2-tx-without-credits': (47, 'FT-CR-05', '+FTILE_FAULT_PORT=2 +FTILE_PARTNER_CREDITS=small', 'rp', 'mp4x4hp', 2),
    'port2-parity': (0, 'FT-PA-01', '+FTILE_PAR_FAULT +FTILE_PAR_FAULT_PORT=2', 'rp', 'mp4x4hp', 2),
    # rx_par_err_o: one data bit of the first RX TLP with data is corrupted after the parity was generated, the IP's check at the input of its RX buffer fires (FT-PA-02)
    'x16rp-rx-parity': (0, 'FT-PA-02', '+FTILE_RX_PAR_FAULT', 'rp', 'xrphp16', 0),
    'port1-rx-parity': (0, 'FT-PA-02', '+FTILE_RX_PAR_FAULT +FTILE_RX_PAR_FAULT_PORT=1', 'rp', 'mp4x4hp', 1),
    'port3-rx-parity': (0, 'FT-PA-02', '+FTILE_RX_PAR_FAULT +FTILE_RX_PAR_FAULT_PORT=3', 'rp', 'mp4x4hp', 3),
}

# TLP Bypass (guide 3.3; samples/ftile_x16_bp_up.json = bpx16u, ptile_2x8_bp_ud.json = bp2x8ud (port 0 Upstream, port 1 Downstream), ptile_4x4_bp_dn.json = bp4x4dn): the Upstream
# application never completes its first Configuration write (FT-BP-01, FAULT 60 of rtl/ftile_up_ref); a Downstream application sends without the credits
FAULTS['bp-up-cfg-write-not-completed'] = (60, 'FT-BP-01', '', 'up', 'bpx16u', 0)
FAULTS['bp-mixed-port0-up-cfg-write-not-completed'] = (60, 'FT-BP-01', '+FTILE_FAULT_PORT=0', 'up', 'bp2x8ud', 0)
FAULTS['bp-4x4-port3-dn-tx-without-credits'] = (47, 'FT-CR-05', '+FTILE_FAULT_PORT=3 +FTILE_PARTNER_CREDITS=small', 'rp', 'bp4x4dn', 3)

# the write-back flow of the Upstream application (rtl/ftile_up_ref, Tbl 45): the first write to the Power Management Control register is never written back (61: FT-BP-08, with the
# checker's bound shortened to 400 cycles: the run is not long enough for the default 5000), the Power State is written back before the Completion of the write that set it (62: FT-BP-09)
FAULTS['bp-up-pmcsr-not-written-back'] = (61, 'FT-BP-08', '+FTILE_WB_LIMIT=400', 'up', 'bpx16u', 0)
FAULTS['bp-up-d3hot-before-completion'] = (62, 'FT-BP-09', '', 'up', 'bpx16u', 0)
FAULTS['bp-mixed-port0-up-pmcsr-not-written-back'] = (61, 'FT-BP-08', '+FTILE_WB_LIMIT=400 +FTILE_FAULT_PORT=0', 'rp', 'bp2x8ud', 0)
FAULTS['bp-4x4-port1-up-d3hot-before-completion'] = (62, 'FT-BP-09', '+FTILE_FAULT_PORT=1', 'up', 'bp4x4up', 1)
FAULTS['bp-4x4-port3-up-pmcsr-not-written-back'] = (61, 'FT-BP-08', '+FTILE_WB_LIMIT=400 +FTILE_FAULT_PORT=3', 'up', 'bp4x4up', 3)

# the receive filter of TL Bypass (Appendix D, serr_out_o, Strip ECRC: crates/ftile-carc/src/bpf.rs `FAULTS`): the shell's filter deviates in one way (+FTILE_BP_FAULT=<n>, of port <k> with
# +FTILE_BP_FAULT_PORT=<k>) and the checker, which recomputes the decision from what arrived, names the rule. The Strip ECRC faults (5, 7) run on the samples with strip_ecrc (the `...s` tags),
# fault 6 (the digest removed although Strip ECRC is off) and the others on the samples without.
BPF = {1: ('undefined-type-forwarded', 'FT-BP-02', False), 2: ('poisoned-dropped', 'FT-BP-03', False), 3: ('malformed-unreported', 'FT-BP-04', False), 4: ('enable-ignored', 'FT-BP-05', False),
       5: ('digest-kept', 'FT-BP-06', True), 6: ('digest-removed', 'FT-BP-07', False), 7: ('ecrc-unreported', 'FT-BP-04', True), 8: ('spurious-serr', 'FT-BP-05', False)}
for _n, (_name, _rule, _strip) in BPF.items():
    FAULTS[f'bpf-up-{_name}'] = (0, _rule, f'+FTILE_BP_FAULT={_n}', 'up', 'bpx16us' if _strip else 'bpx16u', 0)
    FAULTS[f'bpf-dn-{_name}'] = (0, _rule, f'+FTILE_BP_FAULT={_n}', 'rp', 'bpx16ds' if _strip else 'bpx16d', 0)
# in every port of the bifurcated IPs: (tag, host, ports -> fault numbers)
for _tag, _host, _tag_s, _plan in (('bp4x4up', 'up', 'bp4x4ups', {0: 1, 1: 2, 2: 3, 3: 6}), ('bp4x4dn', 'rp', 'bp4x4dns', {0: 4, 1: 8, 2: 1, 3: 2}), ('bp2x8ud', 'rp', 'bp2x8uds', {0: 1, 1: 2})):
    for _k, _n in _plan.items():
        FAULTS[f'bpf-{_tag}-port{_k}-{BPF[_n][0]}'] = (0, BPF[_n][1], f'+FTILE_BP_FAULT={_n} +FTILE_BP_FAULT_PORT={_k}', _host, _tag, _k)
for _tag, _host, _plan in (('bp4x4ups', 'up', {0: 5, 1: 7}), ('bp4x4dns', 'rp', {2: 5, 3: 7}), ('bp2x8uds', 'rp', {0: 7, 1: 5})):
    for _k, _n in _plan.items():
        FAULTS[f'bpf-{_tag}-port{_k}-{BPF[_n][0]}'] = (0, BPF[_n][1], f'+FTILE_BP_FAULT={_n} +FTILE_BP_FAULT_PORT={_k}', _host, _tag, _k)

# the F-tile's `rx_st_tlp_abort_o` (FT-BP-10): never asserted for a TLP with a bad digest (9, Strip ECRC on), asserted for a poisoned TLP with a good one (10)
FAULTS['bpf-up-abort-missing'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=9', 'up', 'bpx16us', 0)
FAULTS['bpf-dn-abort-missing'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=9', 'rp', 'bpx16ds', 0)
FAULTS['bpf-up-abort-spurious'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=10', 'up', 'bpx16u', 0)
FAULTS['bpf-dn-abort-spurious'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=10', 'rp', 'bpx16d', 0)
FAULTS['bpf-bp4x4ups-port3-abort-missing'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=9 +FTILE_BP_FAULT_PORT=3', 'up', 'bp4x4ups', 3)
FAULTS['bpf-bp4x4dn-port0-abort-spurious'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=10 +FTILE_BP_FAULT_PORT=0', 'rp', 'bp4x4dn', 0)
FAULTS['bpf-bp2x8uds-port1-abort-missing'] = (0, 'FT-BP-10', '+FTILE_BP_FAULT=9 +FTILE_BP_FAULT_PORT=1', 'rp', 'bp2x8uds', 1)

# the x8x8 entries of Tbl 41 with an Endpoint (EP*/UP = samples/ftile_2x8_ep_up.json = bp2x8eu, UP/EP* = ptile_2x8_up_ep.json = bp2x8ue): a fault of the Endpoint port's application, of the Upstream
# port's application and of the Upstream port's receive filter, each in its own port (the run ends in the checker of THAT port, the other port passes)
FAULTS['eu-port0-ep-over-mps'] = (4, 'FT-ID-03', '+FTILE_FAULT_PORT=0', 'dma_e2e', 'bp2x8eu', 0)
FAULTS['eu-port1-up-cfg-write-not-completed'] = (60, 'FT-BP-01', '+FTILE_FAULT_PORT=1', 'dma_e2e', 'bp2x8eu', 1)
FAULTS['eu-port1-up-malformed-unreported'] = (0, 'FT-BP-04', '+FTILE_BP_FAULT=3 +FTILE_BP_FAULT_PORT=1', 'dma_e2e', 'bp2x8eu', 1)
FAULTS['eu-port1-up-pmcsr-not-written-back'] = (61, 'FT-BP-08', '+FTILE_WB_LIMIT=400 +FTILE_FAULT_PORT=1', 'dma_e2e', 'bp2x8eu', 1)
FAULTS['ue-port0-up-poisoned-dropped'] = (0, 'FT-BP-03', '+FTILE_BP_FAULT=2 +FTILE_BP_FAULT_PORT=0', 'dma_e2e', 'bp2x8ue', 0)
FAULTS['ue-port0-up-d3hot-before-completion'] = (62, 'FT-BP-09', '+FTILE_FAULT_PORT=0', 'dma_e2e', 'bp2x8ue', 0)
FAULTS['ue-port1-ep-tag-reuse'] = (5, 'FT-ID-02', '+FTILE_FAULT_PORT=1', 'dma_e2e', 'bp2x8ue', 1)

# the four Root Ports of samples/ftile_4x4_hp.json: the hot plug event / AER root error that is never serviced, in every port (the run ends in the checker of THAT port,
# after the other ports have printed their PASS verdicts: run_all.sh's expectation is per port)
for _k in range(4):
    FAULTS[f'port{_k}-hot-plug-unserviced'] = (45, 'FT-HP-01', f'+FTILE_FAULT_PORT={_k}', 'rp', 'mp4x4hp', _k)
    FAULTS[f'port{_k}-aer-unserviced'] = (46, 'FT-AE-01', f'+FTILE_FAULT_PORT={_k}', 'rp', 'mp4x4hp', _k)

if __name__ == '__main__':
    a = sys.argv[1:]
    if a == ['--list']:
        print('\n'.join(FAULTS))
    elif len(a) == 2 and a[1] in FAULTS and a[0] in ('--id', '--rule', '--args', '--host', '--tag', '--port'):
        f = FAULTS[a[1]]
        print({'--id': f[0], '--rule': f[1], '--args': f'+FTILE_FAULT={f[0]} {f[2]}'.strip(), '--host': f[3], '--tag': f[4], '--port': f[5] if len(f) > 5 else 0}[a[0]])
    else:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
