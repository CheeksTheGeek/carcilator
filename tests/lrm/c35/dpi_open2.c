#include "svdpi.h"
int c_obounds(const svOpenArrayHandle a) { return svSize(a, 1) * 1000 + (svLow(a, 1) == svRight(a, 1) ? svLow(a, 1) : 9) * 100 + (svHigh(a, 1) - svLow(a, 1) + 1); }
void c_ofill(const svOpenArrayHandle a) { int *p = (int *)svGetArrayPtr(a); for (int k = 0; k < svSize(a, 1); k++) p[k] = 10 * k; }
void c_oinc(const svOpenArrayHandle a) { int *p = (int *)svGetArrayPtr(a); for (int k = 0; k < svSize(a, 1); k++) p[k] += 1; }
double c_orsum(const svOpenArrayHandle a) { double *p = (double *)svGetArrayPtr(a); double s = 0; for (int k = 0; k < svSize(a, 1); k++) s += p[k]; return s; }
int c_o2d(const svOpenArrayHandle a) { int *p = (int *)svGetArrayPtr(a); return svSize(a, 1) * 10000 + svSize(a, 2) * 100 + p[5]; }
