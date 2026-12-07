"""G3: compare the Rust model's lane trace with the oracle's, per node.
Usage: python3 oracle/compare.py <oracle run dir> <rust trace dir>
The oracle records the settled outputs at every falling edge of clk_main (time-stamped); the Rust glue records the outputs of
every clock edge (edge-numbered). Both are sequences of (ElecIdleOut, LinkOut0..15); the comparison aligns them at the offset
that matches the most edges (the oracle also records the edges before the model's first exchange) and reports the first
divergence."""
import subprocess, sys


def load_oracle(path):
    out = subprocess.run(['zstdcat', path], capture_output=True, text=True).stdout
    return [tuple(l.split()[2:]) for l in out.splitlines() if l.startswith('O ')]


def load_rust(path):
    return [tuple(l.split()[2:]) for l in open(path) if l.startswith('O ')]


def best_offset(o, r):
    best = (-1, 0)
    for off in range(-8, 9):
        same = sum(1 for i in range(min(len(r), 400)) if 0 <= i + off < len(o) and o[i + off] == r[i])
        best = max(best, (same, off))
    return best[1]


def main():
    odir, rdir = sys.argv[1], sys.argv[2]
    ok = True
    for node in (0, 1):
        o = load_oracle(f'{odir}/trace_{node}.txt.zst')
        r = load_rust(f'{rdir}/pvh_trace_{node}.txt')
        off = best_offset(o, r)
        n = min(len(r), len(o) - off)
        first = next((i for i in range(n) if o[i + off] != r[i]), None)
        same = sum(1 for i in range(n) if o[i + off] == r[i])
        print(f'node {node}: oracle {len(o)} edges, rust {len(r)} edges, offset {off}, compared {n}, equal {same}, '
              f'first divergence {"none" if first is None else first}')
        if first is not None:
            ok = False
            for i in range(max(0, first - 2), min(n, first + 3)):
                print(f'   {i:5d} oracle {" ".join(o[i + off])}\n         rust   {" ".join(r[i])}')
    print('G3', 'PASS' if ok else 'FAIL')
    return 0 if ok else 1


sys.exit(main())
