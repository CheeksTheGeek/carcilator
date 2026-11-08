import sys,re,subprocess,collections
out=subprocess.run(["perf","script","-i",sys.argv[1],"-F","ip,sym,dso"],capture_output=True,text=True).stdout
c=collections.Counter(); sy=collections.Counter(); n=0
for l in out.splitlines():
    p=l.strip().split(None,1)
    s=p[1] if len(p)>1 else ""; n+=1
    if 'libc.so' in s: k="libc"
    elif re.search(r'u\d+_\d+_b \(',s): k="levelbody"
    elif re.search(r'u\d+_\d+ \(',s): k="unit"
    elif re.search(r'dc\d+b? \(',s): k="cluster"
    elif 'crun' in s: k="crun"
    elif 'carcilator_rt' in s: k="rt"
    elif 'dirty_scan' in s or re.search(r'dw\d \(',s) or 'run_dirty' in s: k="dw/dirty"
    elif '[unknown]' in s: k="kernel"
    else: k="other"
    c[k]+=1; sy[s[:110]]+=1
print("samples",n)
for k,v in c.most_common(): print("%-10s %6.1f%%"%(k,100*v/n))
if len(sys.argv)>2:
    for s,v in sy.most_common(int(sys.argv[2])): print("%5.2f%% %s"%(100*v/n,s))
