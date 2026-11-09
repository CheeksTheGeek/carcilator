#include "svdpi.h"
void c_open(const svOpenArrayHandle a, int *sum) {
  int lo = svLeft(a, 1), hi = svRight(a, 1); int s = 0;
  int n = svSize(a, 1);
  for (int k = 0; k < n; k++) { int *p = (int *)svGetArrElemPtr1(a, lo + (hi >= lo ? k : -k)); s += *p; }
  *sum = s;
}
