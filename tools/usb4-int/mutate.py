#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Mutation testing of the checker code and the interface code this integration added.

Each mutant is one text replacement in one source file; the test named for it must fail ("killed"). Every cargo test runs under `prlimit --as=8589934592 -- timeout <s>`
(a kill by the cap or the timeout counts as killed, the un-mutated tree is run first and must pass). A file is restored with `git checkout -- <file>` after every mutant, so the
tree must be committed first. Survivors need an `explained` text (equivalent mutants).

Usage: mutate.py <out.tsv>
"""
import os
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
ENV = dict(os.environ, PATH='/root/.cargo/bin:' + os.environ['PATH'], CARGO_TARGET_DIR=os.environ.get('CARGO_TARGET_DIR', '/mnt/bulk/carc-target/usb4int'),
           TMPDIR=os.environ.get('TMPDIR', '/mnt/bulk/carc-scratch-models/usb4int/tmp'), CARGO_PROFILE_RELEASE_DEBUG='0', CARGO_BUILD_JOBS='4')
CPUS = os.environ.get('CPUS', '1-15,17-31')

T_LP = ['-p', 'usb4', '--test', 'boundary_lp']
T_RLP = ['-p', 'usb4', '--test', 'router_lp']
T_ASYM = ['-p', 'usb4-ll', '--test', 'neg_rtasym', 'x10_the_link_checker']
T_GAP = ['-p', 'usb4-int', '--test', 'gap']
T_LOWPOWER = ['-p', 'usb4-int', '--test', 'lowpower', 'gen3']
T_RTASYM_ALL = ['-p', 'usb4-ll', '--test', 'neg_rtasym']

CHK = 'crates/usb4/src/chk.rs'
RTR = 'crates/usb4/src/router.rs'
ARR = 'crates/usb4-ll/src/checker/arr.rs'
ASY = 'crates/usb4-ll/src/checker/asym.rs'
LIB = 'crates/usb4-int/src/lib.rs'

# (id, file, old, new, test args, timeout s, explained survivor text or '')
MUTANTS = [
    ('chk-lp-skip', CHK, 'if l.is_some_and(|l| l.low_power[0] || l.low_power[1]) {\n                continue;', 'if l.is_some_and(|l| false && (l.low_power[0] || l.low_power[1])) {\n                continue;', T_LP, 600, ''),
    ('chk-lp-and', CHK, 'l.low_power[0] || l.low_power[1]) {\n                continue;', 'l.low_power[0] && l.low_power[1]) {\n                continue;', T_LP, 600, ''),
    ('chk-lp-restart', CHK, 'if k.0 == link && h.last_grant != 0 {\n                    h.last_grant = t;', 'if k.0 == link && h.last_grant != 0 {\n                    h.last_grant = h.last_grant;', T_LP, 600, ''),
    ('chk-lp-restart-cond', CHK, 'if !on && !lp[0] && !lp[1] {', 'if !on {', T_LP, 600, 'equivalent: restarting at the first of two wakes and again at the second leaves the same state once both are awake, and while one end still sleeps the interval is not judged at all'),
    ('chk-lp-restart-link', CHK, 'if k.0 == link && h.last_grant != 0 {\n                    h.last_grant = t;', 'if k.0 != link && h.last_grant != 0 {\n                    h.last_grant = t;', T_LP, 600, ''),
    ('chk-removed-grant', CHK, 'if r.hop != 0 && self.hops.get(&(link, ddir, r.hop)).is_some_and(|h| h.removed) {', 'if r.hop != 0 && self.hops.get(&(link, ddir, r.hop)).is_some_and(|h| false && h.removed) {', T_LP, 600, ''),
    ('chk-removed-hop0', CHK, 'if r.hop != 0 && self.hops.get(&(link, ddir, r.hop)).is_some_and(|h| h.removed) {', 'if self.hops.get(&(link, ddir, r.hop)).is_some_and(|h| h.removed) {', T_LP, 600, 'killed by the Carcilator runs of tools/usb4/run_all.sh (U4-F4 after a hot re-plug), not by a Rust test: the first Credit Grant of HopID 0 after a Link was removed and came back'),
    ('rtr-lp-grant', RTR, 'if a.grant_due[h] || (!a.low_power && now >= a.last_grant[h] + GRANT_PERIOD) {', 'if a.grant_due[h] || (now >= a.last_grant[h] + GRANT_PERIOD) {', T_RLP, 600, ''),
    ('rtr-lp-due', RTR, 'if a.grant_due[h] || (!a.low_power && now >= a.last_grant[h] + GRANT_PERIOD) {', 'if (!a.low_power && a.grant_due[h]) || (!a.low_power && now >= a.last_grant[h] + GRANT_PERIOD) {', T_LOWPOWER, 900, ''),
    ('rtr-lp-sync', RTR, '|| !self.adapters[ai].link_up || self.adapters[ai].low_power {', '|| !self.adapters[ai].link_up {', T_RLP, 600, 'equivalent for the tests of this tree: a Credit Sync is due every 32 ms and the 2 ms windows of router_lp.rs never reach one; the Carcilator runs (U4-F3 / SyncLowPower in the clx runs of 10 s) are what would catch it'),
    ('asym-arrival-lane0', ASY, 'if l == 0 || !a.active || a.stage != 4 || p != a.init || self.ext.lp.ex.active {', 'if !a.active || a.stage != 4 || p != a.init || self.ext.lp.ex.active {', T_RTASYM_ALL, 1200, ''),
    ('asym-arrival-stage', ASY, '|| !a.active || a.stage != 4 || p != a.init', '|| !a.active || a.stage != 5 || p != a.init', T_ASYM, 900, ''),
    ('asym-arrival-init', ASY, '|| !a.active || a.stage != 4 || p != a.init', '|| !a.active || a.stage != 4 || p == a.init', T_ASYM, 900, ''),
    ('asym-arrival-off', ASY, 'self.ext.lp.ex = lp4::Exit { active: true, init: 1 - p, t0: t, cl0s: true, asym: true, ..lp4::Exit::default() };', 'self.ext.lp.ex = lp4::Exit::default();', T_ASYM, 900, ''),
    ('asym-arrival-init-dir', ASY, 'init: 1 - p, t0: t', 'init: p, t0: t', T_ASYM, 900, ''),
    ('asym-lfps-keep', ASY, 'if !(self.ext.lp.ex.active && self.ext.lp.ex.asym && self.ext.lp.ex.init == d) {', 'if true {', T_ASYM, 900, ''),
    ('arr-burst', ARR, 'if burst {\n                    bursts.push((p, l));\n                }', 'if false {\n                    bursts.push((p, l));\n                }', T_ASYM, 900, ''),
    ('gap-off', LIB, 'Gen::G3 => 16,\n            Gen::G4 => return 0,', 'Gen::G3 => 0,\n            Gen::G4 => return 0,', T_GAP, 900, ''),
    ('gap-lanes', LIB, 'one * self.port.n_lanes().min(2)', 'one', T_GAP, 900, ''),
    ('wake-objecting', LIB, '|| self.objecting) && st', ') && st', T_LOWPOWER, 900, ''),
    ('settle', LIB, 'let settled = t >= self.active_since + RESUME_SETTLE_PS;', 'let settled = true;', T_LOWPOWER, 900, ''),
]


def run(args, timeout):
    cmd = ['prlimit', '--as=8589934592', '--', 'taskset', '-c', CPUS, 'timeout', str(timeout), 'cargo', 'test', '-j4', '--release'] + args
    p = subprocess.run(cmd, cwd=ROOT, env=ENV, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return p.returncode


def main():
    out = open(sys.argv[1], 'w')
    out.write('id\tfile\tresult\tnote\n')
    for tests in {tuple(m[4]) for m in MUTANTS}:
        rc = run(list(tests), 1800)
        if rc != 0:
            print('un-mutated tree fails', tests)
            sys.exit(1)
    bad = 0
    for mid, f, old, new, tests, to, why in MUTANTS:
        path = os.path.join(ROOT, f)
        src = open(path).read()
        if src.count(old) != 1:
            print(f'{mid}: pattern found {src.count(old)} times')
            out.write(f'{mid}\t{f}\tBAD PATTERN\t\n')
            bad += 1
            continue
        open(path, 'w').write(src.replace(old, new))
        try:
            rc = run(tests, to)
        finally:
            subprocess.run(['git', 'checkout', '--', f], cwd=ROOT, check=True)
        res = 'killed' if rc != 0 else ('survived (explained)' if why else 'SURVIVED')
        if res == 'SURVIVED':
            bad += 1
        out.write(f'{mid}\t{f}\t{res}\t{why}\n')
        out.flush()
        print(mid, res, flush=True)
    out.write(f'unexplained survivors: {bad}\n')
    print('unexplained survivors:', bad)
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
