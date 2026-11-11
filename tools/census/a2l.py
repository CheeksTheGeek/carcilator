import sys,pickle,subprocess,numpy as np
# a2l.py pkl binary stride out.pkl : llvm-symbolizer -i over executed bytes at stride; (off, rate, [(func, file, line, col)])
pk=pickle.load(open(sys.argv[1],'rb')); binp=sys.argv[2]; st=int(sys.argv[3])
T0=pk['T0']; cb=pk['cb']; cyc=pk['cycles']
idx=np.nonzero(cb>0)[0]; idx=idx[(idx%st)==0]
inp='\n'.join('0x%x'%(T0+i) for i in idx)+'\n'
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer','-e',binp,'--inlines','-demangle=false'],input=inp,capture_output=True,text=True).stdout.split('\n\n')
out=[]
for i,blk in zip(idx,r):
    ls=blk.strip('\n').split('\n'); fr=[]
    for j in range(0,len(ls)-1,2):
        f,loc=ls[j],ls[j+1]
        p,_,c=loc.rpartition(':'); p,_,l=p.rpartition(':')
        fr.append((f,p,l,c))
    out.append((int(i),cb[i]/cyc,fr))
pickle.dump(out,open(sys.argv[4],'wb')); print(len(out))
