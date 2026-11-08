import subprocess,re,collections,sys
out=subprocess.run(["perf","script","-i",sys.argv[1],"-F","ip,sym,dso"],capture_output=True,text=True).stdout
c=collections.Counter();n=0
def kind(s):
    if 'libc.so' in s: return 'libc'
    if re.search(r'crun\d',s): return 'crun'
    if re.search(r'ccm\d',s): return 'ccm'
    if re.search(r'm\d+dc\d+',s): return 'dc cluster'
    if re.search(r'm\d+u\d+_\d+_b',s): return 'level body'
    if re.search(r'm\d+u\d+_\d+',s): return 'unit'
    if re.search(r'm\d+dw\d',s): return 'dw'
    if 'static_eval' in s: return 'static_eval'
    if 'dirty_scan' in s: return 'dirty_scan'
    if 'run_dirty' in s: return 'run_dirty'
    if 'kernel' in s: return 'kernel'
    return 'other:'+re.sub(r'\d+','#',s)[:50]
for l in out.splitlines():
    s=l.strip().split(None,1)[-1] if l.strip() else ""
    if not s: continue
    n+=1; c[kind(s)]+=1
print(n)
for k,v in c.most_common(20): print(f"{100*v/n:5.1f}% {k}")
