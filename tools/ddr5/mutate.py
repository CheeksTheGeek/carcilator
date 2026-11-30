#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Mutation run of the DDR5 timing checker (crates/ddr5/src/mutation.rs, cargo feature `mutation`).

For every limit of the checker (every Rule at the nCK level, +-1, plus the literal limits `lit:*` and tCK(avg)) the test binaries run with
DDR5_MUTATE=<kind>:<name>:<delta>. A mutant is `killed` when any test fails, `survived` when all pass although the mutated limit was consulted
(DDR5_MUTATE_MARK file written), `na` when the limit was never consulted by any test (a coverage gap). Output TSV: label, spec, status, killed-by.

  tools/ddr5/mutate.py <out.tsv> [--cores 1-15,17-31] [--jobs 12]
  CARGO_TARGET_DIR must point outside the repository.
"""
import os, re, subprocess, sys, tempfile, concurrent.futures as cf

HERE = os.path.dirname(os.path.abspath(__file__)) + '/../..'
LITS = ['tCATM_CS_Exit_max', 'tCATM_Entry_nck', 'tCATM_Entry_ps', 'tCSL_nck', 'tCSL_SRexit_nck', 'tCSTM_Entry_nck', 'tDQSS_half_ps',
        'tECSc_nck', 'tINIT1_ps', 'tINIT2_ps', 'tINIT3_ps', 'tINIT4_ps', 'tMC_MPC_Hold', 'tMC_MPC_Setup', 'tMPC_CS_max', 'tMPC_CS_min',
        'tRAS_max_ps', 'tREFI_burst_n', 'tREFI_mult', 'RAAMMT_n', 'ECS_EC0_min', 'ECS_RETC', 'tPGM_ps', 'tPGMPST_ps']
# Rules without a numeric limit passed to Device::need (event / value rules): no `rule:` mutant exists; rules whose numeric limit is a literal
# are mutated through their `lit:` keys instead (LITS above).
NO_NEED = {'cmd_rfu', 'crc_write', 'cs_2n', 'cs_second', 'mr_all_idle', 'mr_cl', 'mr_combination', 'mr_reserved', 'mr_rtp', 'mr_tccd_l',
           'mr_wr', 'pda_select', 'rd_train_mode', 'refsb_mode', 'state', 'wl_mode', 'x_clock', 'x_cmd', 'x_data', 'zq_order', 'tWPRE',
           'mpc_cs', 'tCATM_CS_Exit', 'tCATM_Entry', 'tCSL', 'tCSL_SRexit', 'tCSTM_Entry', 'tDQSS', 'tECSc', 'tINIT1', 'tINIT2', 'tINIT3',
           'tINIT4', 'tMC_MPC_Hold', 'tMC_MPC_Setup', 'tPW_RESET', 'tRAS_max', 'tREFI_burst', 'tREFI_postpone', 'RAAMMT', 'ecs_manual', 'ecs_config', 'ppr_guard', 'ppr_entry', 'ppr_cmd', 'ppr_select', 'mr_odtl'}


def rules():
    src = open(HERE + '/crates/ddr5/src/rules.rs').read()
    return re.findall(r'^\s{4}([A-Za-z0-9_]+) => \("([^"]+)"', src, re.M)


def parse_cores(s):
    out = []
    for part in s.split(','):
        if '-' in part:
            a, b = part.split('-')
            out += list(range(int(a), int(b) + 1))
        else:
            out.append(int(part))
    return out


def build():
    p = subprocess.run(['cargo', 'test', '-j2', '-p', 'ddr5', '--release', '--features', 'mutation', '--no-run'], cwd=HERE,
                       capture_output=True, text=True)
    bins = {}
    for m in re.finditer(r'Executable .*\((.*)\)', p.stderr):
        path = m.group(1)
        name = os.path.basename(path).split('-')[0]
        bins[name] = path if os.path.isabs(path) else os.path.join(HERE, path)
    if len(bins) < 4:
        sys.exit('no test binaries: ' + p.stderr[-2000:])
    return bins


def run_one(bins, core, spec):
    mark = tempfile.mktemp(prefix='ddr5mut', dir=os.environ.get('TMPDIR', '/mnt/bulk/carc-scratch-models/ddr5'))
    killed, applied = [], False
    # the CHK suite first (kills nearly everything), then the others
    order = ['chk', 'func', 'features', 'ecc', 'ppr', 'odt', 'exact', 'kat', 'scenario', 'catalogue']
    for b in order:
        if b not in bins:
            continue
        env = dict(os.environ, DDR5_MUTATE=spec, DDR5_MUTATE_MARK=mark)
        r = subprocess.run(['taskset', '-c', str(core), bins[b], '--test-threads=1'], env=env, capture_output=True, text=True, timeout=1200)
        applied = applied or os.path.exists(mark)
        if r.returncode != 0:
            fails = re.findall(r'test (\S+) \.\.\. FAILED', r.stdout)
            killed += [f'{b}::{f}' for f in fails] or [f'{b}::exit{r.returncode}']
            break
    if os.path.exists(mark):
        os.remove(mark)
    if killed:
        return 'killed', ' '.join(killed)
    return ('survived' if applied else 'na'), ''


def main():
    out = sys.argv[1]
    cores = parse_cores('1-15,17-31')
    jobs = 12
    a = sys.argv[2:]
    while a:
        if a[0] == '--cores':
            cores = parse_cores(a[1]); a = a[2:]
        elif a[0] == '--jobs':
            jobs = int(a[1]); a = a[2:]
        else:
            sys.exit('bad arg ' + a[0])
    bins = build()
    targets = []
    for ident, name in rules():
        if ident in NO_NEED:
            continue
        for d in (1, -1):
            targets.append((f'rule {ident}', f'rule:{name}:{d}'))
    for k in LITS:
        for d in (1, -1):
            targets.append((f'lit {k}', f'lit:{k}:{d}'))
    for d in (1, -1):
        targets.append(('rule tCK(avg)', f'rule:tCK(avg):{d}'))
    res = {}
    with cf.ThreadPoolExecutor(max_workers=jobs) as ex:
        futs = {}
        for i, (label, spec) in enumerate(targets):
            futs[ex.submit(run_one, bins, cores[i % jobs % len(cores)], spec)] = (label, spec)
        for f in cf.as_completed(futs):
            label, spec = futs[f]
            res[(label, spec)] = f.result()
    with open(out, 'w') as fh:
        for label, spec in targets:
            st, by = res[(label, spec)]
            fh.write(f'{label}\t{spec}\t{st}\t{by}\n')
    from collections import Counter
    c = Counter(v[0] for v in res.values())
    print('MUTATION-DDR5:', dict(c), 'of', len(targets))


if __name__ == '__main__':
    main()
