import sys,re,subprocess,collections
# usage: kinds.py perf.data binary  -> per kind: samples %, text bytes, nfuncs
data,binp=sys.argv[1],sys.argv[2]
def kind(sym):
    m=re.search(r'\d+([a-z_]+?)(\d*(?:_\d+)*)$',sym)
    s=sym
    for k in ['crun','ccm','cra','dc','dw','icochunk','setchunk','icoloop','setloop','static_eval','grp','gcp','gcm','u0_','wi']:
        if re.search(r'\d+'+k+r'\d',s) or re.search(r'\d+'+k+'$',s) or (k=='u0_' and re.search(r'\d+u0_\d',s)): return k.rstrip('_')
    if 'Vsim' in s: return 'vsim'
    return 'other'
# sizes
nm=subprocess.run(['nm','-S','--size-sort','-C' if False else '-S',binp],capture_output=True,text=True).stdout
sizes=collections.Counter(); cnt=collections.Counter()
for l in nm.splitlines():
    p=l.split()
    if len(p)==4 and p[2] in 'tTwW':
        k=kind(p[3]); sizes[k]+=int(p[1],16); cnt[k]+=1
rep=subprocess.run(['perf','report','-i',data,'--no-children','--sort','sym','--stdio','-F','overhead,sym'],capture_output=True,text=True).stdout
agg=collections.Counter()
for l in rep.splitlines():
    m=re.match(r'\s*([\d.]+)%\s+\[.\]\s+(\S+)',l)
    if m: agg[kind(m.group(2))]+=float(m.group(1))
print('%-12s %8s %10s %7s'%('kind','sample%','text B','funcs'))
for k in sorted(set(agg)|set(sizes),key=lambda k:-agg[k]): print('%-12s %8.2f %10d %7d'%(k,agg[k],sizes[k],cnt[k]))
