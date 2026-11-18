import sys,re,collections,subprocess
# lbrM.py <perf.data> <exe> <base>
data,exe,base=sys.argv[1],sys.argv[2],int(sys.argv[3],16)
p=subprocess.Popen(['perf','script','-i',data,'-F','brstack'],stdout=subprocess.PIPE,text=True)
tot=collections.Counter(); mis=collections.Counter()
for line in p.stdout:
    for e in line.split():
        f=e.split('/')
        if len(f)<4: continue
        fr=int(f[0],16)-base
        tot[fr]+=1
        if f[2]=='M': mis[fr]+=1
import pickle
pickle.dump((tot,mis),open(data+'.pkl','wb'))
print(sum(tot.values()),sum(mis.values()),len(mis))
