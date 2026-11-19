#include "svdpi.h"
typedef struct { int a; int b; } u_t;
int c_pk(const svBitVecVal *p) { return (int)(p[0] & 0xffff); }
int c_pk4(const svLogicVecVal *p) { return (int)(p[0].aval & 0xffff) | (int)(p[0].bval << 16); }
int c_us(const u_t *s) { return s->a * 10 + s->b; }
void c_us_out(u_t *s) { s->a = 11; s->b = 22; }
int c_tsk(int d, int *r) { *r = d * 10; return 0; }
int c_pure(int x) { return x + 1; }
int c_fixed(const int *a) { return a[0] + a[1] + a[2]; }
int c_bits(const svBitVecVal *v, int i) { return svGetBitselBit(v, i); }
