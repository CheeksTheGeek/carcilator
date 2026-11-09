#include "svdpi.h"
#include <string.h>
#include <stdlib.h>
#include <stdio.h>
int c_add(int a, int b) { return a + b; }
long long c_mul64(long long a, long long b) { return a * b; }
double c_half(double x) { return x / 2.0; }
float c_fneg(float x) { return -x; }
unsigned char c_byteu(unsigned char x) { return x + 1; }
signed char c_bytes(signed char x) { return x - 1; }
short c_short(short x) { return x * 2; }
int c_strlen(const char *s) { return (int)strlen(s); }
const char *c_greet(void) { return "hello from C"; }
void c_out(int a, int *o) { *o = a * 3; }
void c_inout(int *io) { *io += 5; }
svBit c_bit(svBit b) { return !b; }
svLogic c_logic(svLogic l) { return l; }
void c_vec(const svBitVecVal *i, svBitVecVal *o) { o[0] = i[0] + 1; o[1] = i[1]; }
int c_pure(int x) { return x * x; }
extern int sv_square(int x);
extern void sv_note(void);
int c_calls_sv(int x) { sv_note(); return sv_square(x) + 1; }
void *c_chandle(void) { static int v = 7; return &v; }
int c_chandle_read(void *h) { return *(int *)h; }
int c_ctx(void) { svScope s = svGetScope(); return s != 0; }
int c_scopename_len(void) { svScope s = svGetScope(); const char *n = svGetNameFromScope(s); return n ? (int)strlen(n) : -1; }
long long c_u64(unsigned long long x) { return (long long)(x >> 1); }
int c_task(int x) { return x ? 0 : 0; }
