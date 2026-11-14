// ss: ss <delay_ms> <window_steps> <nwin> <outprefix> prog args...  single-step census of executed instruction addresses per window
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <signal.h>
#include <sys/ptrace.h>
#include <sys/wait.h>
#include <sys/user.h>
#include <stddef.h>
#include <time.h>
#include <sys/syscall.h>
#define TEXT (48u<<20)
int main(int argc,char**argv){
  int delay=atoi(argv[1]); long ws=atol(argv[2]); int nw=atoi(argv[3]); char*pre=argv[4];
  pid_t c=fork();
  if(!c){ptrace(PTRACE_TRACEME,0,0,0);execv(argv[5],argv+5);_exit(127);}
  int st; waitpid(c,&st,0); // exec stop
  ptrace(PTRACE_SETOPTIONS,c,0,PTRACE_O_TRACECLONE|PTRACE_O_EXITKILL);
  ptrace(PTRACE_CONT,c,0,0);
  pid_t pg=c, worker=c; struct timespec t0,t1; clock_gettime(CLOCK_MONOTONIC,&t0);
  for(;;){
    pid_t w=waitpid(-1,&st,__WALL|WNOHANG);
    if(w>0){
      if(WIFEXITED(st)||WIFSIGNALED(st)){fprintf(stderr,"exited early\n");return 1;}
      if((st>>16)==PTRACE_EVENT_CLONE){unsigned long nt2;ptrace(PTRACE_GETEVENTMSG,w,0,&nt2);worker=nt2;fprintf(stderr,"clone %lu\n",nt2);ptrace(PTRACE_CONT,w,0,0);continue;}
      int sg=WSTOPSIG(st); ptrace(PTRACE_CONT,w,0,(sg==SIGSTOP||sg==SIGTRAP)?0:sg);
    }
    clock_gettime(CLOCK_MONOTONIC,&t1);
    if((t1.tv_sec-t0.tv_sec)*1000+(t1.tv_nsec-t0.tv_nsec)/1000000>delay)break;
    usleep(1000);
  }
  fprintf(stderr,"worker %d\n",worker);
  syscall(SYS_tgkill,c,worker,SIGSTOP);
  for(;;){waitpid(worker,&st,__WALL); if(WIFEXITED(st)){fprintf(stderr,"exited early\n");return 1;} if(WSTOPSIG(st)==SIGSTOP)break; ptrace(PTRACE_CONT,worker,0,WSTOPSIG(st));}
  c=worker;
  char p[64],l[512]; sprintf(p,"/proc/%d/maps",getpid()==0?0:(int)c); 
  unsigned long base=0,lo,hi; FILE*f=fopen(p,"r");
  while(fgets(l,512,f)){ unsigned long off; if(strstr(l,"Vsim")){ sscanf(l,"%lx-%lx %*s %lx",&lo,&hi,&off); base=lo-off; break;} }
  fclose(f); fprintf(stderr,"tid %d base %lx\n",c,base);
  unsigned **cnt=malloc(sizeof(void*)*nw); for(int w=0;w<nw;w++)cnt[w]=calloc(TEXT,4);
  unsigned long nt=0;
  for(int w=0;w<nw;w++){
    for(long i=0;i<ws;i++){
      unsigned long rip=ptrace(PTRACE_PEEKUSER,c,offsetof(struct user_regs_struct,rip),0)-base;
      if(rip<TEXT)cnt[w][rip]++; else nt++;
      ptrace(PTRACE_SINGLESTEP,c,0,0);
      waitpid(c,&st,0);
      if(WIFEXITED(st)){fprintf(stderr,"exited in window %d at %ld\n",w,i);goto out;}
      if(WSTOPSIG(st)!=SIGTRAP){ /* deliver? ignore */ }
    }
    fprintf(stderr,"window %d done\n",w);
  }
out:
  for(int w=0;w<nw;w++){ char fn[300]; sprintf(fn,"%s.%d",pre,w); FILE*o=fopen(fn,"wb"); for(unsigned a=0;a<TEXT;a++) if(cnt[w][a]){unsigned r[2]={a,cnt[w][a]};fwrite(r,4,2,o);} fclose(o);}
  fprintf(stderr,"outside text steps %lu\n",nt);
  kill(pg,SIGKILL); return 0;}
