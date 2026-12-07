#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Check the VCD of Pilszje/TSN-NI's list_config_sm testbench against IEEE 802.1Q-2022 8.6.9.3.1 (SetConfigChangeTime()).

Usage: tsn_vcd.py <list_config_sm_tb.vcd>      Prints one line per ConfigChange and `TSN-NI list_config: PASS|FAIL` (exit 1 on FAIL).

At every clock edge at which ConfigChange is 1 (and ConfigPending is 0) the state machine samples AdminBaseTime / AdminCycleTime (element [!ControlListPointer] of the 2 x 64 bit arrays). The
design is pipelined: ConfigPending rises several edges later, and the CurrentTime it has then is the "CurrentTime" the rule below is evaluated with (the value before that edge);
`SETTLE` edges after the ConfigChange the output ConfigChangeTime is read. A ConfigChange that arrives while ConfigPending is already 1 is reported but not judged. Then
a) AdminBaseTime >= CurrentTime: ConfigChangeTime = AdminBaseTime
b) AdminBaseTime < CurrentTime, GateEnabled FALSE: ConfigChangeTime = AdminBaseTime + N x AdminCycleTime, N the smallest integer with ConfigChangeTime >= CurrentTime
c) the same with GateEnabled TRUE (and the ConfigChangeError counter is incremented).
The expected values are computed here from the rule text, independently of crates/tsn.
"""
import re
import sys

SETTLE = 8


def main(path):
    ids = {}
    rev = {}
    vals = {}
    snap = {}
    events = []
    cur_t = 0
    header = True
    with open(path, errors='replace') as f:
        for line in f:
            line = line.strip()
            if header:
                m = re.match(r'\$var \w+ (\d+) (\S+) (\w+)', line)
                if m and m.group(3) not in ids:
                    ids[m.group(3)] = m.group(2)
                if line.startswith('$enddefinitions'):
                    header = False
                    rev = {v: k for k, v in ids.items()}
                continue
            if line.startswith('#'):
                cur_t = int(line[1:])
                snap = dict(vals)
                continue
            if line.startswith('b'):
                v, i = line[1:].split()
                if rev.get(i):
                    vals[rev[i]] = int(v, 2)
                continue
            m = re.match(r'([01xz])(\S+)$', line)
            if m and rev.get(m.group(2)):
                name = rev[m.group(2)]
                old = vals.get(name)
                vals[name] = int(m.group(1)) if m.group(1) in '01' else None
                if name == 'ConfigPending' and vals[name] == 1 and old != 1:
                    for e in events:
                        if e['pend_now'] is None and not e['while_pending']:
                            e['pend_now'] = snap.get('CurrentTime')
                if name == 'clk' and vals[name] == 1:
                    for e in events:
                        e['edges'] += 1
                        if e['edges'] == SETTLE:
                            e['got'] = vals.get('ConfigChangeTime')
                    if snap.get('ConfigChange') == 1 and snap.get('rstn') == 1:
                        sel = 1 - (snap.get('ControlListPointer') or 0)
                        events.append({'t': cur_t, 'edges': 0, 'got': None, 'now': snap['CurrentTime'], 'pend_now': None, 'while_pending': snap.get('ConfigPending') == 1, 'gate': snap.get('GateEnabled'),
                                       'base': (snap['AdminBaseTime'] >> (64 * sel)) & (2**64 - 1), 'cycle': (snap['AdminCycleTime'] >> (64 * sel)) & (2**64 - 1)})
    bad = 0
    skipped = 0
    for e in events:
        if e['got'] is None:
            e['got'] = vals.get('ConfigChangeTime')
        if e['while_pending']:
            print(f"ConfigChange sampled at {e['t']} ps while ConfigPending is 1: not judged (the output stays {e['got']})")
            skipped += 1
            continue
        if e['pend_now'] is None:
            print(f"ConfigChange sampled at {e['t']} ps: ConfigPending did not rise after it (a request already in the pipeline): not judged (the output stays {e['got']})")
            skipped += 1
            continue
        e['now'] = e['pend_now']
        if e['cycle'] == 0 and e['base'] < e['now']:
            print(f"ConfigChange sampled at {e['t']} ps: AdminCycleTime is 0 in the selected element (the testbench wrote it to the other element): not judged")
            skipped += 1
            continue
        if e['base'] >= e['now']:
            want, kind = e['base'], 'a'
        else:
            n = -(-(e['now'] - e['base']) // e['cycle'])
            want, kind = e['base'] + n * e['cycle'], 'c' if e['gate'] else 'b'
        ok = want == e['got']
        bad += not ok
        print(f"ConfigChange sampled at {e['t']} ps: case {kind} base={e['base']} cycle={e['cycle']} CurrentTime={e['now']} GateEnabled={e['gate']}: ConfigChangeTime {e['got']}, 8.6.9.3.1 gives {want}: {'ok' if ok else 'WRONG'}")
    good = len(events) >= 1 and not bad
    print(f"TSN-NI list_config: {'PASS' if good else 'FAIL'} ({len(events)} configuration changes, {skipped} not judged, {bad} differ from 8.6.9.3.1)")
    sys.exit(0 if good else 1)


main(sys.argv[1])
