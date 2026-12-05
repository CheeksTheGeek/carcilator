#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Version history of the NVMe rules: for every rule of docs/ref/nvme/rules.md the first NVMe Base Specification revision whose text contains the
feature the rule is about (a case-insensitive phrase search of the licensed specification text extracts; no specification text is written out).

Usage: tools/nvme/versions.py [spec extract dir, default /mnt/ssd/carc-models-specs/nvme] > docs/ref/nvme/versions.md
The extracts are `pdftotext -layout` of NVM-Express-1_0e, 1_1b-1, 1_2a, 1_3d, 1_4c, Base-Specification-2.0d and Base-Specification-Revision-2.4.
"""
import os
import re
import sys

D = sys.argv[1] if len(sys.argv) > 1 else '/mnt/ssd/carc-models-specs/nvme'
REVS = [('1.0e', 'NVM-Express-1_0e.txt'), ('1.1b', 'NVM-Express-1_1b-1.txt'), ('1.2a', 'NVM-Express-1_2a.txt'), ('1.3d', 'NVM-Express-1_3d-2019.03.20-Ratified.txt'),
        ('1.4c', 'NVM-Express-1_4c-2021.06.28-Ratified.txt'), ('2.0d', 'NVM-Express-Base-Specification-2.0d-2024.01.11-Ratified.txt'),
        ('2.4', 'NVM-Express-Base-Specification-Revision-2.4-Ratified-2026.07.31.txt')]
TXT = {r: open(os.path.join(D, f), errors='ignore').read().lower() for r, f in REVS}

# rule id -> (phrase whose first appearance dates the feature, note on the rule's revision-dependent wording)
K = {
    'R1': ('Admin Submission Queue Base Address', ''), 'R2': ('Admin Submission Queue Base Address', ''), 'R3': ('Admin Submission Queue Size', ''),
    'R4': ('Admin Completion Queue Base Address', ''), 'R5': ('Memory Page Size Maximum', ''), 'R6': ('Memory Page Size', ''),
    'R7': ('I/O Submission Queue Entry Size', ''), 'R8': ('CSTS.RDY', ''), 'R9': ('Ready (RDY)', ''), 'R10': ('Doorbell Stride', ''),
    'R11': ('Shutdown Notification', ''), 'R12': ('Shutdown Notification', ''), 'R13': ('Submission Queue y Tail Doorbell', 'doorbells are write-only (Transport)'),
    'R14': ('Persistent Memory Region', 'PMRCTL.EN / PMRSTS.NRDY (1.4); 2.0 moved the registers into Base 3.1.4'),
    'V1': ('Controller Ready', 'CAP.TO unit 500 ms in every revision'), 'V2': ('Controller Ready', ''), 'V3': ('Shutdown Status', ''),
    'V4': ('Admin Queue Attributes', 'AQA / ASQ / ACQ are not reset by a Controller Reset in every revision'),
    'V5': ('Contiguous Queues Required', ''), 'V6': ('Version', 'the table of defined VS values grows with every revision (1.0 .. 2.4)'),
    'V7': ('Read command', ''), 'V8': ('Compare', ''), 'V9': ('LBA Out of Range', ''), 'V10': ('Invalid Field in Command', ''),
    'V11': ('Submission Queue Entry Size', ''), 'V12': ('Create I/O Completion Queue', ''), 'V13': ('Asynchronous Event Type', ''),
    'V14': ('Host Read Commands', ''),
    'V16': ('Persistent Memory Region', 'PMRWBM write barriers: 1.4'), 'V17': ('Persistent Memory Region', 'PMRTO: 1.4; PMRTU minutes: later revisions'),
    'V18': ('CMBMSC', 'CMBLOC / CMBSZ cleared while CRE = 0: 1.4 (CMBMSC added)'), 'V19': ('Controller Memory Buffer', ''),
    'V20': ('CMBMSC', 'CMBSTS.CBAI: 1.4 (CMBMSC added)'), 'V21': ('Controller Type', '0h reserved from 1.4'),
    'V22': ('I/O Command Set Independent Identify Namespace', 'CNS 08h mandatory from 2.0'), 'V23': ('Supported Log Pages', '00h and 12h are new in 2.0; 05h optional up to 1.4'),
    'V24': ('Controller Ready Independent of Media', 'CRTO: 2.0'),
    'V25': ('Serial Number', 'ASCII strings: 20h to 7Eh (1.4.2 of 2.4)'),
    'V26': ('Firmware Slot Information', ''),
    'V27': ('Version (VER)','Figure 338 (2.4): nonzero VER from revision 1.2'),
    'V28': ('IEEE OUI Identifier', ''),
    'V29': ('Controller IDs FFF0h to FFFFh', 'Figure 27 of 2.4'),
    'V30': ('Controller List', 'CNS 12h and 13h'),
    'V31': ('RTD3 Entry Latency', ''),
    'V32': ('RTD3 Resume Latency', 'the enable-to-ready part is defined here'),
    'V33': ('Optional Asynchronous Events Supported', ''),
    'V34': ('Namespace Attribute Notices', 'Figure 338 (2.4): optional events are not sent before the host enables them'),
    'V35': ('Controller Attributes', ''),
    'V36': ('RPMB Boot Partition Write Protection', 'Figure 338 (2.4): 00b only up to revision 2.0'),
    'V37': ('Log Page Attributes', ''),
    'V38': ('Number Of Firmware Slots', ''),
    'V39': ('Warning Composite Temperature Threshold', 'Figure 338 (2.4): nonzero from revision 1.2; the order of the two is defined here'),
    'V40': ('Asynchronous Event Request Limit', 'a recommendation of the specification'),
    'V41': ('Power State Descriptor', ''),
    'V42': ('NVMe Qualified Name', 'Figure 338 (2.4): SUBNQN mandatory from revision 1.2.1'),
    'V43': ('Volatile Write Cache', 'Figure 338 (2.4): FB 00b only up to revision 1.3, 01b reserved'),
    'V44': ('Format NVM Attributes', ''),
    'V45': ('Identify Controller Data Structure', 'the reserved bits and bytes of Figure 338 (2.4)'),
    'V46': ('Optional Admin Command Support', ''),
    'V47': ('Persistent Memory Region Capabilities', 'PMRCAP is new in 1.4; the PMRTU, BIR and PMRWBM layout of 1.4c is the one of 2.4'),
    'V48': ('Persistent Memory Region Elasticity Buffer Size', 'PMREBS is new in 1.4'),
    'D1': ('Submission Queue y Tail Doorbell', ''), 'D2': ('Full Queue', ''), 'D3': ('Completion Queue y Head Doorbell', ''), 'D4': ('Empty Queue', ''),
    'D5': ('Submission Queue y Tail Doorbell', ''),
    'Q1': ('Command Identifier', ''), 'Q2': ('PSDT', 'PSDT 11b reserved; 10b / 01b select SGL from 1.1'), 'Q3': ('Create I/O Submission Queue', ''),
    'Q4': ('Delete I/O Completion Queue', ''), 'Q5': ('Invalid Queue Size', ''), 'Q6': ('Invalid Queue Identifier', ''), 'Q7': ('Physically Contiguous', ''),
    'Q8': ('Number of Queues', ''), 'Q9': ('Contiguous Queues Required', ''), 'Q10': ('Interrupt Vector', ''),
    'Q11': ('Physically Contiguous', 'PRP List pointer when PC = 0: 1.0'), 'Q12': ('Physically Contiguous', ''),
    'Q13': ('Controller Memory Buffer', 'CMBSZ.SQS / CQS flags: 1.2'),
    'P1': ('PRP Entry 1', ''), 'P2': ('PRP Entry 2', ''), 'P3': ('PRP List', ''), 'P4': ('PRP List', ''), 'P5': ('Maximum Data Transfer Size', ''),
    'P6': ('SGL Descriptor', 'SGLs: 1.1'), 'P7': ('SGL Descriptor', ''), 'P8': ('SGL Descriptor', ''), 'P9': ('SGL Descriptor', ''), 'P10': ('SGL Descriptor', ''),
    'P11': ('SGL Descriptor', ''), 'P12': ('PRP Entry 2', ''), 'P13': ('Invalid Use of Controller Memory Buffer', 'CDPCILS and the CMB placement restrictions: 1.4'),
    'C1': ('Phase Tag', ''), 'C2': ('SQ Identifier', ''), 'C3': ('Command Identifier', ''), 'C4': ('SQ Head Pointer', ''), 'C5': ('Status Code Type', ''),
    'C6': ('Completion Queue Entry', ''),
    'A1': ('Number of Queues', ''), 'A2': ('Log Page Offset', 'LPOL: 1.3'), 'A3': ('Asynchronous Event Request Limit', ''), 'A4': ('Format NVM', ''),
    'A5': ('Identify', ''), 'A6': ('Feature Identifier Not Saveable', ''), 'A7': ('Feature Identifier', ''), 'A8': ('Invalid Log Page', ''),
    'N1': ('LBA Out of Range', ''), 'N2': ('Invalid Namespace or Format', ''), 'N3': ('Dataset Management', ''), 'N4': ('Invalid Command Opcode', ''),
    'I1': ('Interrupt Vector', ''), 'I2': ('Interrupt Mask Set', ''), 'I3': ('Interrupts Enabled', ''), 'I4': ('Interrupt Coalescing', ''),
    'I5': ('Interrupt Mask Set', 'INTMS / INTMC are for pin and MSI only'),
    'I6': ('MSI-X', 'MSI-X mask / pending semantics: 1.0 (in Base; moved to the PCIe Transport in 2.0)'), 'I7': ('MSI-X', ''), 'I8': ('MSI-X', ''), 'I9': ('MSI-X', ''),
}


def first(phrase):
    p = phrase.lower()
    for r, _ in REVS:
        if p in TXT[r]:
            return r
    return '-'


DOC_REV = {'Base': '2.4', 'NVM': '1.3', 'Transport': '1.4'}   # the revisions every current Source must name
ROUND1 = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'citations_round1.tsv')


def round1():
    """id -> round-1 Source string (Base 2.1 / NVM 1.1 / Transport 1.3 numbering), from tools/nvme/citations_round1.tsv. Rules added after
    round 1 have no entry (empty cell); so have the rules of later lanes whose string already named the current revisions."""
    out = {}
    for line in open(ROUND1).read().split('\n')[1:]:
        if line:
            rid, _name, src = line.split('\t')
            if not re.search(r'\b(Base 2\.4|Transport 1\.4|NVM 1\.3)\b', src):   # rows already citing the current revisions were written after round 1
                out[rid] = src
    return out


def cited(rid, src):
    """The revision family the current Source uses: '2.4' when every document it names carries its current revision
    (Base 2.4, NVM 1.3, Transport 1.4). Fails loudly on a document name without a revision or with another one."""
    names = re.findall(r'\b(Base|NVM|Transport)\s+(?!Express\b)(\S+)', src)
    if not names:
        sys.exit(f'versions.py: NVME-{rid}: Source {src!r} names no document')
    for doc, rev in names:
        if rev != DOC_REV[doc]:
            sys.exit(f'versions.py: NVME-{rid}: Source {src!r}: "{doc} {rev}" is not the current {doc} {DOC_REV[doc]}')
    return '2.4'


def main():
    rows = []
    for line in open(os.path.join(os.path.dirname(os.path.abspath(__file__)), '../../docs/ref/nvme/rules.md')):
        m = re.match(r'\| NVME-([A-Z]+)(\d+) \| (\w+) \| (.*?) \|', line)
        if m:
            rows.append((m.group(1) + m.group(2), m.group(3), m.group(4)))
    old = round1()
    unknown = sorted(set(old) - {'NVME-' + r[0] for r in rows})
    if unknown:
        sys.exit(f'versions.py: citations_round1.tsv names rules that are not in rules.md: {unknown}')
    out = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->', '# NVMe rule version history', '',
           'Generated by `tools/nvme/versions.py` from the licensed specification extracts (no specification text is reproduced). "First seen" is the earliest of',
           'Base 1.0e, 1.1b, 1.2a, 1.3d, 1.4c, 2.0d, 2.4 whose text contains the phrase that names the rule\'s feature; a rule written for a limit the specification',
           'leaves open (`defined here`) has no revision of its own. "Cited" is the revision family of the figure and section numbers in the rule\'s current Source',
           'column: 2.4 means NVM Express Base Specification 2.4, NVM Command Set 1.3 and NVMe over PCIe Transport 1.4 (every Source names its revision). "Round-1',
           'citation" is the Source the rule carried in round 1, in the numbering of Base 2.1, NVM Command Set 1.1 and Transport 1.3 (verbatim from',
           '`tools/nvme/citations_round1.tsv`); it is empty for a rule added after round 1.', '',
           '| Rule | Name | First seen | Cited | Round-1 citation (Base 2.1 / NVM 1.1 / Transport 1.3 numbering) | Note |',
           '|------|------|------------|-------|-----------------------------------------------------------------|------|']
    missing = []
    for rid, name, src in rows:
        phrase, note = K.get(rid, (None, ''))
        if phrase is None:
            missing.append(rid)
            continue
        r1 = old.get('NVME-' + rid, '').replace('|', '\\|')
        out.append(f'| NVME-{rid} | {name} | {first(phrase)} | {cited(rid, src)} | {r1} | {note} |')
    if missing:
        sys.exit(f'versions.py: no keyword for {missing}')
    print('\n'.join(out))


if __name__ == '__main__':
    main()
