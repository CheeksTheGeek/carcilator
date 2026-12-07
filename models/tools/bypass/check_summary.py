#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Check the TL / TLP Bypass receive-filter summary lines of a run (crates/ptile-carc/src/bpf.rs `BpRx::summary`, the `... TL Bypass probes: ...` line) against what the stimulus must have reached:
every probe of the battery sent, the filter forwarded, consumed (Upstream: Appendix D has "No" rows for it), dropped as malformed and reported, the windows in which the application cleared
TLPBYPASS_ERR_EN bits were hit, and with Strip ECRC the digests were stripped (ECRC errors found), without it they were passed.

Usage: check_summary.py <log> <RTILE|PTILE> <up|dn> <strip 0|1> <ports of that role>
Prints one line per verdict; exit 0 when every port of the role has its summary and meets the expectations."""
import re
import sys


def main():
    log, tile, role, strip, n = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4] == '1', int(sys.argv[5])
    text = open(log, errors='replace').read()
    pat = re.compile(rf'^{tile}: TL Bypass receive filter \({"Up" if role == "up" else "Dn"} port, Strip ECRC (on|off)\): arrived (\d+), forwarded (\d+) \((\d+) poisoned\), consumed (\d+), '
                     r'malformed dropped (\d+), ECRC errors (\d+), reported on serr_out_o (\d+) \(enable clear (\d+)\), digest stripped (\d+) / passed (\d+)', re.M)
    rows = pat.findall(text)
    probes = re.findall(rf'^{tile}: TLP? Bypass probes \({"Up" if role == "up" else "Dn"} port\): (\d+) of (\d+) sent.*TLPBYPASS_ERR_EN windows: malformed (\d+) ECRC (\d+), hip_reconfig writes (\d+)', text, re.M)
    bad = []
    if len(rows) != n:
        bad.append(f'{len(rows)} receive-filter summary line(s) of {n} {role} port(s)')
    for r in rows:
        s, arrived, fwd, pois, cons, mal, ecrc_n, rep, enclr, stripped, passed = r[0] == 'on', *map(int, r[1:])
        if s != strip:
            bad.append(f'Strip ECRC {"on" if s else "off"}, expected {"on" if strip else "off"}')
        if not (arrived > 200 and fwd > 100 and pois > 5 and mal > 40 and rep > 20 and enclr >= 1):
            bad.append(f'a port saw too little: arrived {arrived} forwarded {fwd} poisoned {pois} malformed {mal} reported {rep} enable-clear {enclr}')
        if (role == 'up') != (cons > 5):
            bad.append(f'consumed {cons} in a {role} port (Appendix D consumes message types in the Upstream column only)')
        if strip and not (ecrc_n > 40 and stripped > 40 and passed == 0):
            bad.append(f'Strip ECRC on: ECRC errors {ecrc_n}, digests stripped {stripped}, passed {passed}')
        if not strip and not (ecrc_n == 0 and stripped == 0 and passed > 40):
            bad.append(f'Strip ECRC off: ECRC errors {ecrc_n}, digests stripped {stripped}, passed {passed}')
    if len(probes) != n:
        bad.append(f'{len(probes)} probe line(s) of {n} port(s)')
    for sent, total, wm, we, wr in probes:
        if sent != total or int(wm) != 1 or (strip and int(we) != 1) or (not strip and int(we) != 1):
            bad.append(f'probes {sent} of {total}, windows malformed {wm} ECRC {we}')
        if int(wr) < (30 if role == 'up' else 4):
            bad.append(f'only {wr} hip_reconfig write(s)')
    if bad:
        print('    (TL Bypass receive filter: NOT as expected: ' + '; '.join(dict.fromkeys(bad)) + ')')
        raise SystemExit(1)
    r = rows[0] if rows else ()
    print(f'    (TL Bypass receive filter, {n} {role} port(s), Strip ECRC {"on" if strip else "off"}: every probe sent, forwarded {r[2]}, consumed {r[4]}, malformed {r[5]}, reported {r[7]}, enable-clear windows hit)')


if __name__ == '__main__':
    main()
