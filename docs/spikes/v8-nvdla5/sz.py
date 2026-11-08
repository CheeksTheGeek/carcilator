import sys,re,subprocess,collections
out=subprocess.run(["nm","-S",sys.argv[1]],capture_output=True,text=True).stdout
t=collections.Counter();k=collections.Counter()
for l in out.splitlines():
    p=l.split()
    if len(p)!=4 or p[2] not in "tT": continue
    s=int(p[1],16);n=p[3]
    if re.search(r'u\d+_\d+_b$',n): c="levelbody"
    elif re.search(r'7u\d+_\d+$',n): c="unit"
    elif re.search(r'dc\d+b?$',n): c="cluster"
    elif 'carcilator_rt' in n: c="rt"
    elif 'n_top' in n or 'nvdla' in n.lower(): c="gen-other"
    else: c="other"
    t[c]+=s;k[c]+=1
for c in t: print(c,k[c],"%.1f MB"%(t[c]/1e6))
