#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Map every heading of CXL 4.0 chapter 14 (Compliance Testing) to the rules, runs or reasons of crates/cxl.

Usage: compliance.py [--spec TXT] --out-dir docs/ref/cxl [--check]

Reads the table of contents of the 4.0 text (the headings 14.x[.y[.z]]), matches each heading against `MAP` by the longest section prefix and writes
`compliance.tsv` (section, title, status, rule IDs, evidence, reason) and `compliance.md`. Status: `covered` (every behaviour of the section that is observable at the
link / register interface has a rule), `partial` (some of it; the reason says what is left), `oos` (out of scope, with the reason). With --check the script fails when a
heading has no mapping or a mapped rule ID is not in the catalogue (src/rules.rs). The committed tsv is checked again by `tests/catalogue.rs` without the spec.
"""
import argparse
import re
import sys

SPEC = '/mnt/ssd/carc-models-specs/cxl/CXL-Specification_rev4p0_ver1p0_2026February26_clean_evalcopy_v2.txt'

C, P, O = 'covered', 'partial', 'oos'
RUN_LINK = 'tests/negatives.rs; run_all.sh rr68 rr256 rrl256'
RUN_STACK = 'tests/negatives.rs; run_all.sh rr256 (program 2)'
SWACS = ['CXL-SW%d' % i for i in range(1, 19)] + ['CXL-AC%d' % i for i in range(1, 22)]
NO_SWITCH = 'no switch model: the library models a host port and a device (Single Host, Direct Attached)'
SW_ROUTE = 'a single-level HBR switch model (vPPB binding, HDM Target List routing, CXL-SW1..SW18, ACS and AER logging CXL-AC1..AC21) with a two-device topology over three full ports, CXL.io enumeration through the switch by bus number, Type 1 memory / 64-bit prefetchable / I/O windows, the Alternate ranges of the DVSEC for Ports, ISA / VGA Enable, device-originated peer-to-peer traffic under ACS (incl. the Enhanced Capability, Messages, Multi-Function Devices): tests/switch.rs, tests/swwin.rs, tests/swacs.rs, tests/swnew.rs, tests/swmfd.rs, run_all.sh sw (the SystemVerilog decode cxl_swdec.sv as shadow oracle and as DUT)'
NO_SWITCH2 = 'the switch model covers HDM routing and port binding only (tests/switch.rs); this behaviour is not modelled'
GPF_RUNS = 'run_all.sh io256 rr256 (FAIL:CXL-GP1..GP5)'
VIRAL_RUNS = 'run_all.sh d68 rr68 (FAIL:CXL-VR1, FAIL:CXL-VR2)'
NO_SEC = 'security (IDE, CMA/SPDM, TSP) is not modelled; only the TSP opcode variants of CXL.mem are accepted (cfg.tsp)'

# prefix -> (status, [rule ids], evidence, reason)
MAP = {
    '14.0': (C, [], 'README.md', 'chapter introduction; no behaviour of its own'),
    '14.1': (C, ['CXL-DV18', 'CXL-DV19'], 'tests/hdm.rs device_types_clean', 'the DUT kinds: host port, Type 1 / 2 / 3 devices (host-side and device-side models)'),
    '14.2': (P, [], 'run_all.sh', 'SHDA (single host, direct attached) is the topology of every run; one switch-attached topology (SHSW) runs in tests/switch.rs'),
    '14.2.1.2': (P, SWACS, 'run_all.sh sw sw1 (FAIL:CXL-SW1..SW18, FAIL:CXL-AC1..AC21)', 'Single Host, Switch Attached SLD EP: the host-side checkers of three full-port links around one single-level switch; CXL.io enumeration through the switch (bus numbers, IDs, the DVSEC) under Carcilator'),
    '14.2.1.1': (C, [], 'run_all.sh rr68 rr256 rrl256, m68 s256 l256', 'Single Host, Direct Attached SLD EP is the topology of the runs'),
    '14.3': (P, ['CXL-CA1', 'CXL-CA2', 'CXL-CA3', 'CXL-CA4', 'CXL-CA5', 'CXL-CA6', 'CXL-CA7', 'CXL-CA8', 'CXL-CA9', 'CXL-CA10', 'CXL-CA11', 'CXL-CA12', 'CXL-CA13', 'CXL-CA14'],
            RUN_STACK + ' (cache flows: RdShared, ItoMWr, snoop)', 'the message rules the algorithms exercise are checked; the algorithms are traffic generators and are not reproduced: program 2 runs their directed subset'),
    '14.3.6': (P, ['CXL-CA1', 'CXL-CA2', 'CXL-CA3', 'CXL-CA4', 'CXL-IO24'], RUN_STACK, 'application layer / transaction layer tests: the CXL.cache message rules; CXL.io data-path stress is out of scope'),
    '14.4': (C, ['CXL-FL1', 'CXL-FL2', 'CXL-FL3', 'CXL-FL4', 'CXL-LL1', 'CXL-RT1', 'CXL-RT2'], RUN_LINK, ''),
    '14.4.1': (C, ['CXL-FL2', 'CXL-FL3', 'CXL-FL4'], 'tests/negatives.rs HdrReserved', 'reserved fields of CXL.cachemem flits are sent as 0'),
    '14.4.2': (C, ['CXL-RT7', 'CXL-RT8'], 'tests/negatives.rs RetryEscalation', 'CRC error injection until RETRY_PHY_REINIT (retrain request after MAX_NUM_RETRY)'),
    '14.4.3': (O, [], '', 'RETRY_ABORT (link down after MAX_NUM_PHY_REINIT retrains) is not modelled: RT8 covers only the retrain request after MAX_NUM_RETRY (14.4.2)'),
    '14.5': (C, ['CXL-AM1', 'CXL-AM3', 'CXL-AM16'], RUN_LINK, 'ARB/MUX tests'),
    '14.5.1': (C, ['CXL-AM3', 'CXL-AM4', 'CXL-AM5'], RUN_LINK + '; run_all.sh m68 (FAIL:CXL-AM1)', 'Reset to Active transition'),
    '14.5.2': (C, ['CXL-AM16', 'CXL-AM17', 'CXL-AM23'], 'tests/armux.rs; run_all.sh rr256 (CXL.io and CXL.cachemem multiplexed)', 'ARB/MUX multiplexing'),
    '14.5.3': (C, ['CXL-AM6', 'CXL-AM7', 'CXL-AM8', 'CXL-AM9', 'CXL-AM10', 'CXL-AM12'], 'tests/negatives.rs, tests/limits.rs', 'Active to L1.x transition'),
    '14.5.4': (C, ['CXL-AM15', 'CXL-AM16', 'CXL-AM24'], 'tests/negatives.rs SyncResolution', 'L1.x state resolution (Tables 5-3, 5-4)'),
    '14.5.5': (C, ['CXL-AM6', 'CXL-AM24'], 'tests/negatives.rs', 'Active to L2 transition'),
    '14.5.6': (C, ['CXL-AM12', 'CXL-AM24'], 'tests/negatives.rs', 'L1 to Active transition'),
    '14.5.7': (C, ['CXL-AM24'], 'tests/negatives.rs VlsmArcs', 'Reset entry'),
    '14.5.8': (C, ['CXL-AM14', 'CXL-AM15'], 'tests/negatives.rs StatusSync', 'Entry into L0 synchronization'),
    '14.5.9': (C, ['CXL-AM1', 'CXL-AM2', 'CXL-AM7', 'CXL-AM13'], RUN_LINK, 'tests requiring injection capabilities'),
    '14.5.9.1': (O, [], '', 'ARB/MUX bypass is deprecated in CXL 4.0'),
    '14.5.9.2': (C, ['CXL-AM7', 'CXL-AM8', 'CXL-AM9', 'CXL-AM10', 'CXL-AM11'], 'tests/limits.rs (at-limit pairs)', 'PM state request rejection'),
    '14.5.9.3': (C, ['CXL-AM13'], 'run_all.sh rr68 (FAIL:CXL-AM13)', 'unexpected Status ALMP'),
    '14.5.9.4': (C, ['CXL-AM1', 'CXL-AM2'], 'run_all.sh m68 (FAIL:CXL-AM1)', 'ALMP error'),
    '14.5.10': (C, ['CXL-AM19', 'CXL-AM20', 'CXL-AM21', 'CXL-AM22'], 'tests/limits.rs', 'L0p feature'),
    '14.6': (P, ['CXL-FB1', 'CXL-FB13'], RUN_LINK, 'the flit-level behaviour; analogue, SKP and elastic-buffer behaviour is below the link interface'),
    '14.6.1': (C, ['CXL-FL12', 'CXL-FL13'], 'run_all.sh rr68 (FAIL:CXL-FL12)', 'tests applicable to 68B flit mode'),
    '14.6.1.1': (C, ['CXL-FL12'], 'run_all.sh rr68 (FAIL:CXL-FL12)', 'Protocol ID checks'),
    '14.6.1.2': (C, ['CXL-FL13'], 'tests/negatives.rs NullFlit', 'NULL flit'),
    '14.6.1.3': (P, ['CXL-FL12'], 'tests/negatives.rs ProtocolId', 'EDS token: the EDS Protocol IDs are accepted; the PCIe EDS framing token of the CXL.io stream is parsed (CXL-DL1)'),
    '14.6.1.4': (P, ['CXL-FL12'], 'tests/negatives.rs ProtocolId', 'correctable Protocol ID error: single-bit Protocol ID correction is a physical layer function (the 8-bit encoding is replicated)'),
    '14.6.1.5': (C, ['CXL-FL12'], 'tests/negatives.rs ProtocolId', 'uncorrectable Protocol ID error'),
    '14.6.1.6': (C, ['CXL-FL12'], 'tests/negatives.rs ProtocolId', 'unexpected Protocol ID'),
    '14.6.1.7': (C, ['CXL-FB14'], 'tests/negatives.rs EnableAfterL0', 'Recovery.Idle / Config.Idle transition to L0'),
    '14.6.1.8': (C, ['CXL-FL12'], 'tests/negatives.rs ProtocolId', 'uncorrectable mismatched Protocol ID error'),
    '14.6.2': (O, [], '', 'drift buffer: an elastic buffer below the link interface (a physical layer implementation detail)'),
    '14.6.3': (O, [], '', 'SKP ordered set scheduling is below the link interface'),
    '14.6.4': (O, [], '', 'SKP ordered sets leaving the data stream: below the link interface'),
    '14.6.5': (C, ['CXL-FB15', 'CXL-FB17', 'CXL-FB18'], 'tests/negatives.rs; run_all.sh rr68 rr256 rrl256', 'link initialization resolution (Tables 6-12 to 6-14)'),
    '14.6.6': (C, ['CXL-FB15', 'CXL-FB17'], 'tests/negatives.rs', 'hot add link initialization resolution'),
    '14.6.7': (C, ['CXL-FB13', 'CXL-FB14'], 'tests/negatives.rs', 'link speed advertisement'),
    '14.6.8': (C, ['CXL-FB13', 'CXL-FB23'], 'tests/negatives.rs', 'link speed degradation in CXL mode'),
    '14.6.9': (C, ['CXL-FB13'], 'tests/negatives.rs CxlSpeedFloor', 'link speed degradation below 8 GT/s'),
    '14.6.10': (P, ['CXL-FB13', 'CXL-FB16'], 'tests/negatives.rs', 'tests requiring injection capabilities'),
    '14.6.10.1': (O, [], '', 'TLP ends on a flit boundary: CXL.io in 68B flit mode is not modelled (README KNOWN_GAPS)'),
    '14.6.10.2': (C, ['CXL-FB13', 'CXL-FB16'], 'tests/negatives.rs', 'failed CXL mode link up'),
    '14.6.11': (C, ['CXL-FB17', 'CXL-FB10', 'CXL-XF1', 'CXL-XF2'], 'run_all.sh rr256 s256', 'link initialization in standard 256B flit mode'),
    '14.6.12': (C, ['CXL-FB10', 'CXL-FB17', 'CXL-XF11'], 'run_all.sh rrl256 l256', 'link initialization in latency-optimized 256B flit mode'),
    '14.6.13': (C, ['CXL-FB12', 'CXL-FB20'], 'tests/negatives.rs', 'Sync Header bypass'),
    '14.7': (P, SWACS, 'tests/switch.rs, run_all.sh sw', SW_ROUTE),
    '14.7.1': (O, [], '', NO_SWITCH2),
    '14.7.2': (O, [], '', NO_SWITCH2),
    '14.7.3': (P, SWACS, 'tests/switch.rs, tests/swwin.rs, tests/swacs.rs, run_all.sh sw', 'unmanaged HBR switch: CXL.mem routing by the HDM decoder of the Upstream Port, port binding, configuration routing by bus number through the bridge headers, the Type 1 non-prefetchable / 64-bit prefetchable / I/O windows, Bus Master Enable, ACS (the HDM programming by memory TLPs through the windows runs under Carcilator); not modelled: the CXL Alternate Memory / Bus ranges, the ACS Enhanced Capability controls, FM API'),
    '14.7.4': (O, [], '', NO_SWITCH2),
    '14.7.5': (O, [], '', NO_SWITCH2),
    '14.7.6': (O, [], '', NO_SWITCH2),
    '14.7.7': (P, ['CXL-SW1'], 'tests/switch.rs port_binding_decides_reachability', 'bind / unbind of a vPPB to a Downstream Port decides reachability; the FM API commands are not modelled'),
    '14.7.8': (O, [], '', NO_SWITCH2),
    '14.8': (P, ['CXL-IO1', 'CXL-IO2', 'CXL-IO3'], RUN_STACK, 'configuration space registers of an endpoint'),
    '14.8.1': (C, ['CXL-IO22'], 'tests/io.rs', 'device presence: function 0 carries the DVSECs'),
    '14.8.2': (C, ['CXL-IO2', 'CXL-IO3', 'CXL-IO4', 'CXL-IO5'], 'tests/io.rs; run_all.sh rr256 (FAIL:CXL-IO3)', 'CXL device capabilities'),
    '14.8.3': (O, [], '', 'DOE is not modelled'),
    '14.8.4': (C, ['CXL-IO1'], 'run_all.sh rr256 (FAIL:CXL-IO1)', 'DVSEC control structure (header)'),
    '14.8.5': (C, ['CXL-IO2', 'CXL-IO3', 'CXL-IO4', 'CXL-IO5'], 'tests/io.rs', 'DVSEC CXL Capability'),
    '14.8.6': (C, ['CXL-IO6'], 'tests/io.rs', 'DVSEC CXL Control'),
    '14.8.7': (C, ['CXL-IO7', 'CXL-IO8'], 'tests/io.rs', 'DVSEC CXL Lock'),
    '14.8.8': (C, ['CXL-IO9', 'CXL-IO10', 'CXL-IO11'], 'tests/io.rs', 'DVSEC CXL Capability2 / Control2 / Status2'),
    '14.8.9': (O, [], '', 'Non-CXL Function Map DVSEC: single-function devices only'),
    '14.8.10': (P, ['CXL-SW16'], 'tests/swnew.rs dvsec_for_ports_register_attributes, cases alt_ctl_stuck and alt_nibble_rw; run_all.sh sw (FAIL:CXL-SW16)', 'CXL Extensions DVSEC for Ports of a switch port: header (Capability ID 0023h, Vendor 1E98h, Length 028h, DVSEC ID 0003h) and the Alternate Bus / Memory / Prefetchable registers; the Port Extension Status, the RCRB registers and the other Port Control Extensions behaviours are not modelled'),
    '14.8.11': (O, [], '', 'port control override: port register'),
    '14.8.12': (O, [], '', 'the GPF DVSEC registers are not modelled (the GPF PM VDM flow is: 14.9.8)'),
    '14.8.13': (O, [], '', 'the GPF DVSEC registers are not modelled (the GPF PM VDM flow is: 14.9.8)'),
    '14.8.14': (O, [], '', 'the GPF DVSEC registers are not modelled (the GPF PM VDM flow is: 14.9.8)'),
    '14.8.15': (O, [], '', 'the GPF DVSEC registers are not modelled (the GPF PM VDM flow is: 14.9.8)'),
    '14.8.16': (O, [], '', 'the GPF DVSEC registers are not modelled (the GPF PM VDM flow is: 14.9.8)'),
    '14.8.17': (C, ['CXL-IO14'], 'tests/io.rs', 'DVSEC Flex Bus Port capability header'),
    '14.8.18': (C, ['CXL-IO15', 'CXL-IO16'], 'tests/io.rs', 'DVSEC Flex Bus Port capability / control / status'),
    '14.8.19': (C, ['CXL-IO17', 'CXL-IO18', 'CXL-IO19', 'CXL-IO20', 'CXL-IO21'], 'tests/io.rs; run_all.sh rr256 (FAIL:CXL-IO17)', 'Register Locator'),
    '14.8.20': (O, [], '', 'MLD is not modelled (single logical device)'),
    '14.8.21': (O, [], '', 'MLD is not modelled (single logical device)'),
    '14.8.22': (O, [], '', 'Table Access DOE is not modelled'),
    '14.8.23': (C, ['CXL-IO23'], 'tests/io.rs', 'class code register'),
    '14.8.24': (O, [], '', 'CHMU is not modelled'),
    '14.9': (P, ['CXL-IO8', 'CXL-IO11', 'CXL-IO12'], 'tests/io.rs', 'reset behaviour visible in the DVSEC registers; sleep states, FLR, GPF, hot plug and viral are platform behaviour'),
    '14.9.1': (P, ['CXL-IO8', 'CXL-IO11'], 'tests/io.rs', 'warm reset: the DVSEC state after a Conventional Reset'),
    '14.9.2': (P, ['CXL-IO8'], 'tests/io.rs', 'cold reset: as warm reset (no power-cycle state)'),
    '14.9.3': (O, [], '', 'sleep state: platform power management'),
    '14.9.4': (O, [], '', 'FLR of the PCIe function is not modelled'),
    '14.9.5': (C, ['CXL-IO12', 'CXL-IO13'], 'tests/io.rs (at-limit pairs)', 'CXL range setup time (Memory_Info_Valid within 1 s)'),
    '14.9.6': (O, [], '', 'FLR memory: FLR is not modelled'),
    '14.9.7': (C, ['CXL-IO9', 'CXL-IO11'], 'tests/io.rs', 'CXL_Reset'),
    '14.9.8': (P, ['CXL-GP1', 'CXL-GP2', 'CXL-GP3', 'CXL-GP4', 'CXL-GP5'], GPF_RUNS, 'the GPF PM VDM flow (Phase 1, barrier, Phase 2, responses, quiesce) on the link; the GPF DVSEC registers, the cache write back content and persistence are not modelled'),
    '14.9.9': (O, [], '', 'hot plug is platform behaviour'),
    '14.9.10': (P, ['CXL-VR1', 'CXL-VR2', 'CXL-IO4'], VIRAL_RUNS, 'viral from the device in 68B Flit mode: forced CRC error, RETRY.Ack viral status; the 256B injection flow (flit replay) and the host-side containment actions are not modelled'),
    '14.9.11': (P, ['CXL-VR1', 'CXL-VR2', 'CXL-IO4'], VIRAL_RUNS, 'viral from the device in 68B Flit mode (the link layer is common to CXL.cache and CXL.mem); the 256B injection flow is not modelled'),
    '14.10': (P, ['CXL-IO25'], 'tests/io.rs PmVdmFormat', 'Pkg-C entry: the format of the power management VDMs is checked; the host power state machine is platform behaviour'),
    '14.11': (O, [], '', NO_SEC),
    '14.12': (P, ['CXL-RT1', 'CXL-RT2', 'CXL-RT3', 'CXL-RT5', 'CXL-FL1'], RUN_LINK + ' (corrupted frames recover by retry)', 'link CRC injection is covered (+CXL_CORRUPT_UP / DN runs); AER, poison, viral, media and LSA error injection are not modelled'),
    '14.12.1.4': (P, ['CXL-FL1', 'CXL-RT2', 'CXL-RT3', 'CXL-RT5', 'CXL-RT6'], 'run_all.sh rr68 (PASS with +CXL_CORRUPT_UP / DN)', 'CXL.cache CRC injection: the 68B link layer retry is exercised with CXL.mem traffic; the CXL.cache flows run in 256B flit mode, which has no CRC in the model'),
    '14.12.1.6': (C, ['CXL-FL1', 'CXL-RT2', 'CXL-RT3', 'CXL-RT5', 'CXL-RT6'], 'run_all.sh rr68 (PASS with +CXL_CORRUPT_UP / DN)', 'CXL.mem CRC injection'),
    '14.12.1.7': (P, ['CXL-LL6', 'CXL-LL7', 'CXL-XF12'], 'tests/negatives.rs CreditAccounting', 'flow control injection: credit accounting at the link layer'),
    '14.13': (P, ['CXL-DV15'], RUN_STACK, 'memory mapped register headers'),
    '14.13.1': (C, ['CXL-DV15'], 'run_all.sh rr256 (FAIL:CXL-DV15)', 'CXL capability header'),
    '14.13.2': (O, [], '', 'RAS capability is listed in the array; its registers are not modelled'),
    '14.13.3': (O, [], '', 'security capability: ' + NO_SEC),
    '14.13.4': (O, [], '', 'link capability (CXL.cachemem link registers) is not modelled'),
    '14.13.5': (C, ['CXL-DV2', 'CXL-DV15', 'CXL-DV19'], 'tests/hdm.rs; run_all.sh rr256 (FAIL:CXL-DV19)', 'HDM decoder capability header'),
    '14.13.6': (O, [], '', 'extended security capability: ' + NO_SEC),
    '14.13.7': (O, [], '', 'IDE capability: ' + NO_SEC),
    '14.13.8': (C, ['CXL-DV1', 'CXL-DV14', 'CXL-DV9'], 'run_all.sh rr256 (FAIL:CXL-DV1, FAIL:CXL-DV14)', 'HDM decoder capability register'),
    '14.13.9': (C, ['CXL-DV3', 'CXL-DV4', 'CXL-DV5', 'CXL-DV6'], 'tests/hdm.rs; run_all.sh rr256 (decoders committed with Lock On Commit)', 'HDM decoder commit'),
    '14.13.10': (C, ['CXL-DV7'], 'tests/negatives.rs ZeroSizeDecoder', 'HDM decoder zero size commit'),
    '14.13.11': (O, [], '', 'snoop filter capability: not modelled (host agent only)'),
    '14.13.12': (O, [], '', 'the (legacy) CXL device capabilities array register of the memory device register block is not modelled; DV16 checks the mailbox capability type only'),
    '14.13.13': (O, [], '', 'device status registers (event status) are not modelled'),
    '14.13.14': (P, ['CXL-DV16'], 'run_all.sh rr256 (FAIL:CXL-DV16; mailbox Identify command)', 'primary mailbox: the capability type field and the Identify Memory Device command are checked; the capability header (ID, version, offset, length) is not'),
    '14.13.15': (O, [], '', 'secondary mailbox: not modelled'),
    '14.13.16': (O, [], '', 'memory device status registers are not modelled'),
    '14.13.17': (O, [], '', 'timeout and isolation capability: not modelled'),
    '14.13.18': (O, [], '', 'cachemem extended register ranges: not modelled'),
    '14.13.19': (O, [], '', 'BI route table: switch capability'),
    '14.13.20': (O, [], '', 'BI decoder: the BISnp / BIRsp message rules are covered (CXL-CM13 to CM16); the decoder registers are not modelled'),
    '14.13.21': (O, [], '', 'cache ID route table: switch capability'),
    '14.13.22': (O, [], '', 'cache ID decoder: not modelled'),
    '14.13.23': (O, [], '', 'extended HDM decoder capability: not modelled'),
    '14.13.24': (O, [], '', 'extended metadata capability: not modelled'),
    '14.14': (C, ['CXL-IO12'], 'tests/io.rs', 'memory device tests'),
    '14.14.1': (P, ['CXL-IO12'], 'tests/io.rs', 'DVSEC range 1 size registers: Memory_Info_Valid timing is judged; the size value is a model parameter'),
    '14.14.2': (O, [], '', 'DVSEC range 2: the model has one DVSEC range'),
    '14.15': (O, [], '', 'sticky register tests need a warm-reset domain model'),
    '14.16': (O, [], '', 'test configuration and debug capabilities of the DUT are not part of the protocol'),
}


def toc(spec):
    lines = open(spec, encoding='utf-8', errors='replace').read().split('\n')
    start = next(i for i, l in enumerate(lines) if re.match(r'\s*14\.0\s+CXL Compliance Testing\.{3,}', l))
    out, seen = [], set()
    for l in lines[start:start + 340]:
        m = re.match(r'\s*(14\.\d+(?:\.\d+)*)\s+(.+?)\s*(?:\.{3,}.*)?$', l)
        if m and m.group(1) not in seen:
            seen.add(m.group(1))
            out.append((m.group(1), re.sub(r'\s+', ' ', m.group(2)).strip(' .')))
    return out


def lookup(sec):
    parts = sec.split('.')
    for n in range(len(parts), 1, -1):
        k = '.'.join(parts[:n])
        if k in MAP:
            return k, MAP[k]
    return None, None


def rule_ids(path):
    return set(re.findall(r'"(CXL-[A-Z]+[0-9]+)"', open(path).read()))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--spec', default=SPEC)
    ap.add_argument('--out-dir', required=True)
    ap.add_argument('--rules', default='crates/cxl/src/rules.rs')
    ap.add_argument('--check', action='store_true')
    a = ap.parse_args()
    heads = toc(a.spec)
    ids = rule_ids(a.rules)
    rows, bad = [], []
    for sec, title in heads:
        k, m = lookup(sec)
        if m is None:
            bad.append(f'{sec} {title}: no mapping')
            continue
        st, rl, ev, why = m
        for r in rl:
            if r not in ids:
                bad.append(f'{sec}: unknown rule {r}')
        if st == O and not why:
            bad.append(f'{sec}: out of scope without a reason')
        rows.append((sec, title, st, ' '.join(rl), ev, why))
    if bad:
        print('\n'.join(bad))
        if a.check:
            sys.exit(1)
    with open(f'{a.out_dir}/compliance.tsv', 'w') as f:
        for r in rows:
            f.write('\t'.join(r) + '\n')
    cnt = {s: sum(1 for r in rows if r[2] == s) for s in (C, P, O)}
    with open(f'{a.out_dir}/compliance.md', 'w') as f:
        f.write('# CXL 4.0 chapter 14 (Compliance Testing): mapping\n\n')
        f.write('Generated by `tools/cxl/compliance.py` from the table of contents of the 4.0 text. Every heading of chapter 14 has a status: **covered** (every behaviour of the section that is\n')
        f.write('observable at the link or register interface has a rule), **partial** (some of it, the last column says what is left) or **oos** (out of scope, with the reason).\n')
        f.write('Rule IDs are those of `rules.md`; evidence names the negative-test gate (`tests/negatives.rs` has one scenario per rule), the at-limit pairs or the Carcilator runs of `tools/cxl/run_all.sh`.\n\n')
        f.write(f'{len(rows)} headings: {cnt[C]} covered, {cnt[P]} partial, {cnt[O]} out of scope.\n\n')
        f.write('| Section | Title | Status | Rules | Evidence | Note |\n|---|---|---|---|---|---|\n')
        for sec, title, st, rl, ev, why in rows:
            f.write(f'| {sec} | {title} | {st} | {rl} | {ev} | {why} |\n')
    print(f'{len(rows)} headings: {cnt}')


if __name__ == '__main__':
    main()
