#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Licence boundary gate: no GPL-3.0-or-later crate may depend (directly or transitively, normal / dev / build dependencies) on a proprietary crate of this repository.

Every crate under <root>/crates is read from its Cargo.toml (or, for the Carcilator foreign-module crates that are generated and out of the workspace, Cargo.toml.in); its
`license` and its path dependencies decide the graph. Dependencies that leave the repository (carcilator-rt) are ignored: they are not crates of this repository.
Also checked: LICENSE.md lists exactly the crates whose manifest says GPL-3.0-or-later (a mismatch is a violation: the file is the statement of the boundary).

Usage: license_gate.py [--root DIR] [--selftest]
Exit 0 = clean; 1 = a violation (each printed as `VIOLATION: <gpl crate> -> <chain> -> <proprietary crate>`).
--selftest: copy nothing; build the graph in memory, inject a deliberate GPL -> proprietary edge into a clean copy of it and require the checker to report it (and that the
real graph is clean), so that the gate is proven able to fail.
"""
import os
import re
import sys
import tomllib

GPL = 'GPL-3.0-or-later'


def load(root):
    crates = {}
    base = os.path.join(root, 'crates')
    for d in sorted(os.listdir(base)):
        for fn in ('Cargo.toml', 'Cargo.toml.in'):
            p = os.path.join(base, d, fn)
            if os.path.exists(p):
                # a template may carry the @CARC_RT@ placeholder inside a string: still valid TOML
                # a bare @PLACEHOLDER@ outside a string (hbm2-carc's feature list) is blanked
                t = tomllib.loads(re.sub(r'(?<!")@[A-Z0-9_]+@(?!")', '', open(p).read()))
                break
        else:
            continue
        pkg = t.get('package', {})
        lic = pkg.get('license')
        if lic is None and pkg.get('license', {}) == {}:
            lic = None
        deps = []
        for sec in ('dependencies', 'dev-dependencies', 'build-dependencies'):
            for name, spec in t.get(sec, {}).items():
                if isinstance(spec, dict) and 'path' in spec:
                    tgt = os.path.basename(os.path.normpath(os.path.join(base, d, spec['path'])))
                    if os.path.exists(os.path.join(base, tgt)):
                        deps.append((tgt, sec))
        crates[d] = {'license': lic, 'deps': deps}
    return crates


def is_gpl(c):
    return c['license'] == GPL


def check(crates):
    bad = []
    for name, c in crates.items():
        if not is_gpl(c):
            continue
        seen = {name}
        stack = [(name, [name])]
        while stack:
            cur, chain = stack.pop()
            for dep, sec in crates[cur]['deps']:
                # a dependency's own dev-dependencies are not part of the dependent's graph (cargo tree shows them for the root crate only)
                if dep in seen or dep not in crates or (sec == 'dev-dependencies' and cur != name):
                    continue
                seen.add(dep)
                if not is_gpl(crates[dep]):
                    bad.append(f"VIOLATION: {name} -> {' -> '.join(chain[1:] + [dep])} [{sec}]: {dep} is {crates[dep]['license']}")
                stack.append((dep, chain + [dep]))
    return bad


def license_md(root, crates):
    txt = open(os.path.join(root, 'LICENSE.md')).read()
    sec = txt.split('## 2.')[0]
    listed = set(re.findall(r'^- `crates/([^`]+)`', sec, re.M))
    gpl = {n for n, c in crates.items() if is_gpl(c)}
    out = []
    for n in sorted(gpl - listed):
        out.append(f'VIOLATION: LICENSE.md does not list GPL crate {n}')
    for n in sorted(listed - gpl):
        out.append(f"VIOLATION: LICENSE.md lists {n} as GPL but its manifest says {crates.get(n, {}).get('license')}")
    return out


def main():
    args = sys.argv[1:]
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
    if '--root' in args:
        root = os.path.abspath(args[args.index('--root') + 1])
    crates = load(root)
    gpl = sorted(n for n, c in crates.items() if is_gpl(c))
    bad = check(crates) + license_md(root, crates)
    for b in bad:
        print(b)
    print(f'license gate: {len(crates)} crates, {len(gpl)} GPL ({", ".join(gpl)}), {len(bad)} violation(s)')
    rc = 1 if bad else 0
    if '--selftest' in args:
        # a deliberate violation must be reported
        victim = gpl[0]
        target = next(n for n, c in crates.items() if not is_gpl(c))
        crates[victim]['deps'].append((target, 'dependencies'))
        injected = check(crates)
        ok = any(victim in b and target in b for b in injected)
        print(f"selftest: injected {victim} -> {target}: {'caught' if ok else 'NOT CAUGHT'}")
        if not ok:
            rc = 1
    return rc


if __name__ == '__main__':
    sys.exit(main())
