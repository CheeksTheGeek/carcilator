#include "svdpi.h"
typedef struct { char c; int i; double d; long long l; short s; } mix_t;
typedef struct { int a[3]; mix_t m; } nest_t;
typedef struct { svLogicVecVal w[2]; svBitVecVal bv; svLogic one; } vec_t;
int c_mix(const mix_t *s) { return s->c == -2 && s->i == 1000 && s->d == 2.5 && s->l == 5000000000LL && s->s == -7; }
void c_mix_inout(mix_t *s) { s->c -= 1; s->i += 1; s->d += 1.0; s->l += 1; s->s -= 1; }
int c_nest(const nest_t *s) { return s->a[0] == 1 && s->a[1] == 2 && s->a[2] == 3 && s->m.c == 4 && s->m.i == 5 && s->m.d == 0.5 && s->m.l == 6 && s->m.s == 7; }
void c_nest_out(nest_t *s) { s->a[0] = 100; s->a[1] = 200; s->a[2] = 300; s->m.c = 1; s->m.i = 55; s->m.d = 1.25; s->m.l = 2; s->m.s = 3; }
int c_desc(const int *a) { return a[0] == 10 && a[1] == 20 && a[2] == 30; }
void c_desc_out(int *a) { a[0] = 7; a[1] = 8; a[2] = 9; }
int c_2d(const int (*a)[3]) { return a[0][0] == 1 && a[0][2] == 3 && a[1][0] == 10 && a[1][2] == 30; }
int c_arrstruct(const mix_t *a) { return a[0].i == 2 && a[0].d == 3.0 && a[1].i == 20 && a[1].l == 40 && a[1].s == 50; }
int c_vec(const vec_t *v) { return v->w[0].aval == 0x3456789a && v->w[0].bval == 0 && v->w[1].aval == 0x12 && v->bv == 0xc3 && v->one == sv_1; }
void c_vec_out(vec_t *v) { v->w[0].aval = 0xbcdef012; v->w[0].bval = 0; v->w[1].aval = 0x0a; v->w[1].bval = 0; v->bv = 0x5a; v->one = sv_z; }
