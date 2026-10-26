#include <stdio.h>
#include "svdpi.h"
extern int sv_add(int, int);
extern void sv_task(const svBitVecVal*, svBitVecVal*);
int call_back(int x) {
  svBitVecVal i[3] = {1, 2, 3}, o[3];
  sv_task(i, o);
  printf("task %08x %08x %08x scope=%s\n", o[2], o[1], o[0], svGetNameFromScope(svGetScope()));
  return sv_add(x, 100);
}
void out_only(int a, int* o, int* io) { *o = a * 2; *io += a; }
