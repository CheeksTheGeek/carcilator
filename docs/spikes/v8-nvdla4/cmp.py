import sys,csv
base,new=sys.argv[1],sys.argv[2]
def load(p):
    d={}
    for l in open(p):
        f=l.rstrip("\n").split("\t")
        if len(f)>=3 and not f[0].startswith("#") and f[0]!="test": d[f[0]]=f[2]
    return d
b,n=load(base),load(new)
common=[k for k in n if k in b]
pf=[k for k in common if b[k]=="pass" and n[k]!="pass"]
fp=[k for k in common if b[k]!="pass" and n[k]=="pass"]
print("tests",len(n),"pass",sum(v=="pass" for v in n.values()),"in baseline",len(common),"baseline pass among them",sum(b[k]=="pass" for k in common))
print("pass->fail",len(pf),pf[:20]); print("fail->pass",len(fp),fp[:10])
