import sys, os, re, subprocess, shutil
mode, f = sys.argv[1:3]
here = os.path.dirname(os.path.abspath(__file__))
work = os.environ['WORK']
exp = f[:-3] + '.exp'
want = [l for l in open(exp).read().split('\n') if l]
src = open(f).read().split('\n')
dropped = {}  # id -> diag
base = os.path.basename(f)[:-3]
d = os.path.dirname(f)
tmpd = os.path.join(work, 'src-' + mode + '-' + os.path.basename(d)); os.makedirs(tmpd, exist_ok=True)
tmp = os.path.join(tmpd, base + '.sv')
for k in ('.args', '.flags', '.check.py', '.c', '.cpp', '.rs'):
    if os.path.exists(f[:-3] + k): shutil.copy(f[:-3] + k, tmp[:-3] + k)
# SDF files named by $sdf_annotate calls sit next to the probe
import glob
for sdf in glob.glob(os.path.join(d, '*.sdf')) + glob.glob(os.path.join(d, '*.map')):
    shutil.copy(sdf, tmpd)
for sub in ('lib', 'ex'):
    if os.path.isdir(os.path.join(d, sub)):
        shutil.copytree(os.path.join(d, sub), os.path.join(tmpd, sub), dirs_exist_ok=True)
out = ''
for it in range(60):
    open(tmp, 'w').write('\n'.join(src))
    out = subprocess.run([os.path.join(here, 'run.sh'), mode, tmp], capture_output=True, text=True, errors='replace').stdout
    open(os.path.join(work, 'judge-%s-%s-%s.out' % (mode, os.path.basename(d), base)), 'w').write(out)
    m = re.search(r'%%Error[^:]*: [^:\n]*?%s\.sv:(\d+):\d+: (.*)' % re.escape(base), out)
    if any(l.startswith(('PASS ', 'FAIL ')) for l in out.split('\n')) or not m: break
    ln = int(m.group(1)) - 1
    mm = re.search(r'CHK\("([^"]*)"', src[ln]) if 0 <= ln < len(src) else None
    if not mm: break
    dropped[mm.group(1)] = m.group(2)[:150]
    src[ln] = ''
got = set(out.split('\n'))
ran = any(l.startswith(('PASS ', 'FAIL ')) for l in got) or any(w in got for w in want) or any('Verilator:' in l for l in got)
for w in want:
    wid = w.split(' ', 1)[1] if w.startswith('PASS ') else None
    if wid in dropped: print(mode, f, 'UNSUP', w, '|', dropped[wid])
    elif not ran and w.startswith('PASS '):
        e = next((l for l in out.split('\n') if 'rror' in l), out.split('\n')[0])
        print(mode, f, 'NORUN', w, '|', e[:150])
    else: print(mode, f, 'PASS' if w in got else 'FAIL', w)
for l in got:
    if l.startswith('FAIL '): print(mode, f, 'REPORTED', l)
