#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Find, for every rule of crates/ucie/src/rules.rs, the first UCIe revision (1.0 / 1.1 / 2.0 / 3.0 / 4.0) whose specification text contains the phrases the rule rests on, and
generate crates/ucie/src/rules_since.rs (`Rule::since`).

Usage: rule_since.py [--specs DIR] [--check]
The phrase table below is the evidence: a rule is "since" the first revision whose text dump contains EVERY phrase of its entry (whitespace-normalised, case-insensitive).
A rule none of whose revisions match is reported and keeps 4.0 (the base revision of this work); the README lists the rules whose phrases were found only in 4.0.
"""
import argparse
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))
OUT = os.path.join(ROOT, 'crates/ucie/src/rules_since.rs')
REVS = ['1p0', '1p1', '2p0', '3p0', '4p0']
NAME = {'1p0': '1.0', '1p1': '1.1', '2p0': '2.0', '3p0': '3.0', '4p0': '4.0'}

P = {
    'SbWordLen': ['64-bit serial packet'],
    'SbGap': ['separated by a minimum of 32 bits low'],
    'SbIdle': ['sideband', 'held low'],
    'SbClock': ['800 MT/s'],
    'SbCp': ['Control Parity'],
    'SbDp': ['Data Parity'],
    'SbOpcode': ['Sideband Packet Opcode Encodings'],
    'SbReserved': ['Format for Register Access Requests'],
    'SbIds': ['srcid and dstid'],
    'SbMsgCode': ['Message Encodings for Messages without Data'],
    'SbTag': ['Tag is a 5-bit field'],
    'SbCpl': ['Completion Status'],
    'SbOrphan': ['8ms timeout'],
    'SbTimeout': ['8ms timeout'],
    'SbPriority': ['Priority Sideband Packet'],
    'SbUie': ['Receivers of sideband packets must check for Data or Control parity errors'],
    'CpPayload': ['Adapter Compliance', 'Compliance Mode'],
    'CpParam': ['Adapter Compliance', 'Parameter exchange'],
    'CpReq': ['Link State Injection Control'],
    'CpRsp': ['Link State Injection Control'],
    'CpMode': ['PHY only Link Training'],
    'CpFlr': ['Force Link Reset'],
    'LdOrder': ['LinkReset or Disabled'],
    'LdDown': ['Disabled transition takes priority'],
    'LtGraph': ['Link Training State Machine', 'TRAINERROR'],
    'LtOwner': ['MBINIT.REPAIRMB'],
    'LtOrder': ['MBINIT.REPAIRVAL result req'],
    'LtExit': ['must exit to'],
    'LtTimeout': ['residency timeout of 8 ms'],
    'LtResetDwell': ['minimum of 4 ms'],
    'LtPattern': ['holding low for 1 ms'],
    'LtTrainerror': ['TRAINERROR Entry req'],
    'LtParam': ['Maximum Data Rate'],
    'RtResolve': ['must resolve according to'],
    'PnTri': ['tri-stated'],
    'PnX': ['Transmitters are tri-stated'],
    'PnTrack': ['Track Transmitter is held low'],
    'PnClock': ['held differential low'],
    'MbValid': ['asserted for the first 4 UI'],
    'MbClkDiff': ['differential low'],
    'MbUi': ['4 GT/s'],
    'MbPostamble': ['postamble'],
    'MbPark': ['alternate between differential high'],
    'MbDataClock': ['Data to Clock Training and Test Modes'],
    'MbContinuous': ['Free running clock mode is defined as'],
    'MbStrobe': ['Strobe mode', 'Free running clock mode'],
    'TrClock': ['128 iterations of clock repair pattern'],
    'TrValid': ['VALTRAIN'],
    'TrLaneId': ['Per Lane ID'],
    'TrLfsr': ['{LFSR_clear_error req}'],
    'LnReversal': ['Lane reversal is discovered and applied'],
    'LnRepair': ['Lane remapping is accomplished by'],
    'SbMirror': ['redundant sideband', 'TXDATASBRD'],
    'SbResult': ['sideband data-clock Receiver combination detection'],
    'SbFunctional': ['Sideband Data/Clock', 'functional sideband'],
    'LnApply': ['Apply repair req', 'Repair Address for TRD_P[1]'],
    'LnRetest': ['applied repair is checked by UCIe Module by repeating'],
    'LnDegrade': ['Standard Package Logical Lane Map', 'Transmitters of the disabled Lanes'],
    'AdCrc': ['The CRC generator polynomial'],
    'AdHeader': ['Flit Header'],
    'AdSeq': ['Explicit Sequence number'],
    'AdAckNak': ['Ack or Nak'],
    'AdReplay': ['REPLAY_TIMEOUT_FLIT_COUNT'],
    'AdNop': ['D2D Adapter NOP Flit'],
    'AdParam': ['FinCap.Adapter'],
    'PrFormat': ['Standard 256B End Header Flit Format'],
    'PrStack': ['Stack Identifier'],
    'RgRead': ['UCIe Link DVSEC'],
    'RgRo': ['RsvdP'],
    'RgW1c': ['RW1C'],
    'RgUndef': ['D2D/PHY Register Block'],
    'PmRequest': ['LinkMgmt.RDI.Req.L1'],
    'PmResponse': ['must respond to it within'],
    'PmEntry': ['PM entry is considered successful and complete once both sides'],
    'PmExit': ['LinkMgmt.RDI.Rsp.Active', 'finished any Link retraining steps'],
    'PmRetry': ['permitted to retry PM entry handshake'],
    'AdCrc2': ['68B Flit Format', 'CRC message Byte 65'],
    'AdHdr2': ['Flit Header for Format 2 with Retry'],
    'PdsHdr': ['Pause of Data Stream'],
    'PdsSeq': ['bitwise inverted value of'],
    'PdsLen': ['at least two subsequent 64B chunks'],
    'PdsZero': ['Pause of Data Stream', 'all 0 value data'],
    'PdsReplay': ['must be inserted when Retry is triggered'],
    'PdsIdle': ['does not de-assert lp_irdy'],
    'RawData': ['Raw Format', 'without any modification'],
    'RlParity': ['Runtime Link Testing using Parity', 'ParityByte X'],
    'RlOrder': ['ParityFeature.Req', 'must not request Retrain exit'],
    'RlLog': ['Runtime Link Testing Parity Log'],
    'CrPattern': ['clock repair pattern', 'TRDCK_L only'],
    'CrDetect': ['at least 16 consecutive iterations of clock repair pattern'],
    'CrPlan': ['Clock or Track is unrepairable'],
    'CrRemap': ['Clock and Track Lane repair implementation'],
    'CrCheck': ['check the repair success by applying clock repair pattern'],
    'CrValPattern': ['TRDVLD_L along with the forwarded clock'],
    'CrValDecide': ['interconnect cannot be repaired'],
    'NrHdr': ['Flit Header for Format 2 without Retry'],
    'NrCrc': ['strongly recommended to treat a CRC error as an Uncorrectable Internal Error'],
    'NoFormat': ['not able to determine a valid protocol or Flit Format'],
    'MtOpcode': ['Management Port Message'],
    'MtFlit': ['Management Flit'],
    'SfesNeg': ['Sideband Feature Extensions Supported'],
    'MtpBit': ['MTP bit'],
    'PmAdapter': ['All Adapter LSMs'],
    'PmAdapterUp': ['RDI SM must be in Active before Adapter LSM'],
    'RdStall': ['Stallreq/Ack Mechanism'],
    'RdStallUse': ['Stallreq/Ack mechanism must be used'],
    'FdStall': ['Stallreq/Ack Mechanism'],
    'FdStallUse': ['Stallreq/Ack mechanism must only be used'],
    'RecalTrack': ['RECAL.track pattern init req'],
    'RecalIdle': ['Track recalibration iterations'],
    'RgHw': ['Parameter Exchange Successful'],
    'RgLink': ['Raw Format Enable'],
    'RdState': ['RDI State Machine'],
    'RdEntry': ['Reset State rules'],
    'RdIrdy': ['lp_irdy'],
    'RdTrdy': ['pl_trdy'],
    'RdPm': ['RDI PM flow'],
    'FdState': ['FDI State Machine'],
    'FdRxActive': ['Rx_active_req'],
    'FdEntry': ['FDI Bring up flow'],
    'MbxAccess': ['Sideband Mailbox'],
    'MpmFormat': ['Management Port Gateway Capabilities'],
    'MpgInit': ['Init Done'],
    'MpgCredit': ['Credit Return'],
    'MpgVc': ['NumVC'],
    'MpgHeartbeat': ['Heartbeat'],
    'MpgDown': ['Heartbeat timeout'],
    'MpgInitTimeout': ['Init Done', 'timeout'],
    'CxlOrder': ['AdvCap.CXL', 'FinCap.CXL'],
    'CxlFin': ['FinCap.CXL', 'CXL.io capable/enable'],
    'CxlDlp': ['DLP Byte 2'],
    'CxlRoute': ['CXL.cachemem Flit'],
    'StackAlternate': ['not send consecutive flits from the same protocol stack'],
    'StackMsg': ['Stack1_Enable'],
    'StackRoute': ['single bit stack identifier'],
    'ShpAlternate': ['Explicit Sequence number Flits and Ack/Nak Flits alternate'],
    'ShpNopSeq': ['both NOP flits or Payload flits are permitted to be used to complete the Sequence Number Handshake Phase'],
    'ShpTimeout': ['Sequence Number Handshake Phase timeout and exit to Link Retrain is 128 Flits'],
}


def norm(t):
    return re.sub(r'\s+', ' ', t).lower()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--specs', default='/mnt/ssd/carc-models-specs/ucie')
    ap.add_argument('--check', action='store_true')
    a = ap.parse_args()
    texts = {}
    for r in REVS:
        fs = [f for f in os.listdir(a.specs) if f'rev{r}' in f and f.endswith('.txt')] if os.path.isdir(a.specs) else []
        if fs:
            texts[r] = norm(open(os.path.join(a.specs, fs[0]), errors='replace').read())
    if len(texts) != len(REVS):
        print('specification text dumps not all present: keeping the committed file')
        return 0
    rules = re.findall(r'^\s+(\w+) => \("UC-', open(os.path.join(ROOT, 'crates/ucie/src/rules.rs')).read(), re.M)
    rows = []
    missing = []
    for rule in rules:
        ph = P.get(rule)
        if ph is None:
            missing.append(rule)
            continue
        found = None
        for r in REVS:
            if all(norm(p) in texts[r] for p in ph):
                found = r
                break
        if found is None:
            print(f'  {rule}: no revision contains {ph}')
            found = '4p0'
        rows.append((rule, NAME[found]))
    for m in missing:
        print(f'  {m}: no phrase entry')
    out = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
           '// Generated by tools/ucie/rule_since.py (the first UCIe revision whose text contains the phrases of the rule); do not edit.',
           'use crate::rules::Rule;', '', 'impl Rule {', "    /// The UCIe revision in which the rule's subject first appears in the specification text.",
           "    pub fn since(self) -> &'static str {", '        match self {']
    for rule, rev in rows:
        out.append(f'            Rule::{rule} => "{rev}",')
    out += ['        }', '    }', '}']
    s = '\n'.join(out) + '\n'
    if a.check:
        return 0 if open(OUT).read() == s else 1
    with open(OUT, 'w') as f:
        f.write(s)
    from collections import Counter
    print(Counter(r for _, r in rows))
    return 0 if not missing else 1


if __name__ == '__main__':
    sys.exit(main())
