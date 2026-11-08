import sys,re,subprocess,collections
V=sys.argv[2]
sz={}
for l in subprocess.run(["nm","-S",V],capture_output=True,text=True).stdout.splitlines():
    p=l.split()
    if len(p)==4 and p[2] in "tT": sz[p[3]]=int(p[1],16)
out=subprocess.run(["perf","script","-i",sys.argv[1],"-F","ip,sym,dso"],capture_output=True,text=True).stdout
cnt=collections.Counter()
for l in out.splitlines():
    p=l.strip().split(None,1)
    if len(p)<2: continue
    s=p[1].rsplit(" (",1)[0]
    cnt[s]+=1
def cls(s):
    if re.search(r'u\d+_\d+_b$',s): return "levelbody"
    if re.search(r'u\d+_\d+$',s): return "unit"
    if re.search(r'dc\d+b?$',s): return "cluster"
    if 'crun' in s: return "crun"
    return "other"
tot=collections.Counter(); n=collections.Counter(); tot3=collections.Counter()
for s,c in cnt.items():
    k=cls(s)
    if s in sz:
        n[k]+=1; tot[k]+=sz[s]
        if c>=3: tot3[k]+=sz[s]
for k in n: print("%-10s %6d fns hot-sampled, %7.2f MB total size (%.2f MB with >=3 samples)"%(k,n[k],tot[k]/1e6,tot3[k]/1e6))
print("all", sum(tot.values())/1e6)
