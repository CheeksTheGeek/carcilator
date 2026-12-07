#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Licence boundary gate: no GPL-3.0-or-later crate may depend (directly or transitively, normal / dev / build dependencies) on a proprietary crate of this repository.

Every crate under <root>/crates is read from its Cargo.toml (or, for the Carcilator foreign-module crates that are generated and out of the workspace, Cargo.toml.in); its
`license` and its path dependencies decide the graph. Dependencies that leave the repository (carcilator-rt) are ignored: they are not crates of this repository.
Also checked: LICENSE.md and the README.md licence section list exactly the crates whose manifest says GPL-3.0-or-later (a mismatch is a violation: the file is the statement of the boundary).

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


def license_md_text(txt, crates):
    sec = txt.split('## 2.')[0]
    listed = set(re.findall(r'^- `crates/([^`]+)`', sec, re.M))
    gpl = {n for n, c in crates.items() if is_gpl(c)}
    out = []
    for n in sorted(gpl - listed):
        out.append(f'VIOLATION: LICENSE.md does not list GPL crate {n}')
    for n in sorted(listed - gpl):
        out.append(f"VIOLATION: LICENSE.md lists {n} as GPL but its manifest says {crates.get(n, {}).get('license')}")
    return out


def readme_text(txt, crates):
    """README.md's licence section lists exactly the GPL crates too."""
    sec = txt.split('## Licence')[-1]
    listed = set(re.findall(r'`crates/([^`]+)`', sec.split('- **Everything else**')[0]))
    gpl = {n for n, c in crates.items() if is_gpl(c)}
    out = [f'VIOLATION: README.md does not list GPL crate {n}' for n in sorted(gpl - listed)]
    out += [f"VIOLATION: README.md lists {n} as GPL but its manifest says {crates.get(n, {}).get('license')}" for n in sorted(listed - gpl)]
    return out


def license_md(root, crates):
    return license_md_text(open(os.path.join(root, 'LICENSE.md')).read(), crates) + readme_text(open(os.path.join(root, 'README.md')).read(), crates)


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
        crates[victim]['deps'].pop()
        if not ok:
            rc = 1
        # and so must a LICENSE.md that disagrees with the manifests (the real file is clean; there is no tolerated mismatch)
        txt = open(os.path.join(root, 'LICENSE.md')).read()
        other = next(n for n, c in crates.items() if not is_gpl(c) and True)
        cases = [
            ('a GPL crate missing from the list', txt.replace(f'- `crates/{victim}`\n', '', 1), f'does not list GPL crate {victim}', True),
            ('a proprietary crate listed as GPL', txt.replace('- any other file', f'- `crates/{other}`\n- any other file', 1), f'lists {other} as GPL', True),
            ('a listed crate whose manifest says proprietary (no tolerance)', txt, f'lists {victim} as GPL but its manifest says LicenseRef-Proprietary', True),
        ]
        rd = open(os.path.join(root, 'README.md')).read()
        got = [x for x in readme_text(rd.replace(f'`crates/{victim}`', '`crates/none`', 1), crates) if f'does not list GPL crate {victim}' in x]
        print(f"selftest: README.md with a GPL crate missing from the list: {'reported' if got else 'not reported'}: {'ok' if got else 'WRONG'}")
        if not got:
            rc = 1
        for what, t, needle, must in cases:
            if t == txt and must and not what.startswith('a listed crate'):
                print(f'selftest: could not build the case {what}')
                rc = 1
                continue
            saved = crates[victim]['license']
            if what.startswith('a listed crate'):
                crates[victim]['license'] = 'LicenseRef-Proprietary'
            got = [b for b in license_md_text(t, crates) if needle in b]
            crates[victim]['license'] = saved
            good = bool(got) == must
            print(f"selftest: LICENSE.md with {what}: {'reported' if got else 'not reported'}: {'ok' if good else 'WRONG'}")
            if not good:
                rc = 1
    return rc


if __name__ == '__main__':
    sys.exit(main())
