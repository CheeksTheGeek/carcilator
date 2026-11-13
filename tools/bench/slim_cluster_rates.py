# slim_cluster_rates.py: join a CARC_PROF_CL profile (prof/cl.counts) with CARC_HOT_LOG (prof/hot.log): cluster rarity by run rate per evaluation, and how well the static hot::estimate predicts it. lane v9-xslim, docs/spikes/v9-xslim.md
import sys
EV=98352.0
runs={}
for l in open('prof/cl.counts'):
    f=l.split()
    if len(f)>=3: runs[int(f[0])]=int(f[1])
hot={}
for l in open('prof/hot.log'):
    f=l.split(); hot[int(f[0])]=(int(f[2]),float(f[3]))  # cost bytes, p_est
slow={}
for l in open('runs/xcl.err'):
    if l.startswith('CARC_XCL cluster='):
        a=dict(x.split('=') for x in l.split()[1:]); slow[int(a['cluster'])]=(int(a['fast']),int(a['slow']))
n=len(hot); tc=sum(c for c,_ in hot.values())
print('clusters',n,'total cost bytes',tc,'total runs',sum(runs.values()))
for tau in (0.02,0.05,0.1,0.3,1.0):
    R=[c for c in hot if runs.get(c,0)/EV<tau]
    print('rate<%.2f: clusters %4d  cost %.1f%%  runs %.2f%%'%(tau,len(R),100*sum(hot[c][0] for c in R)/tc,100*sum(runs.get(c,0) for c in R)/sum(runs.values())))
# static estimate separation
import statistics
rare=[c for c in hot if runs.get(c,0)/EV<0.1]
for th in (0.05,0.1,0.2,0.3,0.5,0.7):
    S=[c for c in hot if hot[c][1]<th]
    inter=[c for c in S if c in set(rare)]
    print('est<%.2f: %4d clusters, cost %.1f%%; precision(rate<0.1) %.2f recall %.2f; runs share of picked %.2f%%'%(th,len(S),100*sum(hot[c][0] for c in S)/tc,len(inter)/max(1,len(S)),len(inter)/len(rare),100*sum(runs.get(c,0) for c in S)/sum(runs.values())))
