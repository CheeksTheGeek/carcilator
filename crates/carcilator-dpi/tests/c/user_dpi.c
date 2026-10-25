/* SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0 */
/* A hand-written DPI-C file in the style users write: only svdpi.h, no simulator headers.
 * Called from tests/c_dpi.rs. */
#include <stdio.h>
#include <string.h>
#include "svdpi.h"

/* Query a 1-D open array of <=32-bit bit elements and sum it. info gets nine ints. */
int c_sum_1d(const svOpenArrayHandle h, int *info) {
    info[0] = svDimensions(h);
    info[1] = svLow(h, 1);
    info[2] = svHigh(h, 1);
    info[3] = svLeft(h, 1);
    info[4] = svRight(h, 1);
    info[5] = svIncrement(h, 1);
    info[6] = svSize(h, 1);
    info[7] = svSizeOfArray(h);
    info[8] = svGetArrayPtr(h) != NULL;
    int sum = 0;
    for (int i = svLow(h, 1); i <= svHigh(h, 1); ++i) {
        svBitVecVal v = 0;
        svGetBitArrElem1VecVal(&v, h, i);
        sum += (int)v;
    }
    return sum;
}

/* Fill a 2-D array through the C-variadic spelling. */
void c_fill_2d(const svOpenArrayHandle h) {
    for (int i = svLow(h, 1); i <= svHigh(h, 1); ++i)
        for (int j = svLow(h, 2); j <= svHigh(h, 2); ++j) {
            svBitVecVal v = (svBitVecVal)(i * 100 + j);
            svPutBitArrElemVecVal(h, &v, i, j);
        }
}

int c_read_2d(const svOpenArrayHandle h, int i, int j) {
    svBitVecVal v = 0xdeadbeef;
    svGetBitArrElemVecVal(&v, h, i, j);
    return (int)v;
}

int c_elem_ptr_2d(const svOpenArrayHandle h, int i, int j) {
    int *p = (int *)svGetArrElemPtr(h, i, j);
    return p ? *p : -1;
}

/* Wide (80-bit) elements: read element i into out[0..2], write the words reversed to i+1. */
void c_wide(const svOpenArrayHandle h, int i, svBitVecVal *out) {
    svGetBitArrElem1VecVal(out, h, i);
    svBitVecVal rev[3] = {out[2], out[1], out[0]};
    svPutBitArrElem1VecVal(h, rev, i + 1);
}

/* 4-state accessors: aval round-trips, bval reads as zero. */
void c_logic(const svOpenArrayHandle h, svLogicVecVal *out) {
    svGetLogicArrElem1VecVal(out, h, 0);
    svLogicVecVal w[2] = {{0x12345678u, 0xffffffffu}, {0x9abcdef0u, 0xffffffffu}};
    svPutLogicArrElem1VecVal(h, w, 1);
}

/* Single-bit element accessors on a byte array. */
int c_bits_elem(const svOpenArrayHandle h) {
    svPutBitArrElem1(h, 3, 0); /* value is masked to one bit */
    svPutLogicArrElem1(h, 2, 1); /* sv_z: only bit 0 is stored by Verilator */
    return svGetBitArrElem1(h, 0) * 10 + svGetLogicArrElem1(h, 1);
}

void c_oob(const svOpenArrayHandle h) {
    svBitVecVal v = 0;
    svGetBitArrElem1VecVal(&v, h, 9999);   /* index out of bounds */
    svGetBitArrElem2VecVal(&v, h, 0, 0);   /* wrong dimension count */
}

/* Context functions. out receives seven ints. */
int c_scope(char *name, int cap, char *file, int fcap, int *line, int *out) {
    svScope s = svGetScope();
    if (!s) return 0;
    snprintf(name, (size_t)cap, "%s", svGetNameFromScope(s));
    const char *f = NULL;
    int l = 0;
    int ok = svGetCallerInfo(&f, &l);
    snprintf(file, (size_t)fcap, "%s", f ? f : "");
    *line = l;
    static int key;
    out[0] = svGetScopeFromName("top.sub") == s;
    svPutUserData(s, &key, (void *)(long)42);
    out[1] = (int)(long)svGetUserData(s, &key);
    svTimeVal t;
    memset(&t, 0, sizeof t);
    svGetTime(s, &t);
    out[2] = (int)t.low;
    out[3] = (int)t.high;
    int32_t u = 99, g = 99, p = 99;
    svGetTimeUnit(s, &u);
    svGetTimeUnit(NULL, &g);
    svGetTimePrecision(s, &p);
    out[4] = u;
    out[5] = g;
    out[6] = p;
    return ok;
}

/* svSetScope / svGetScope sequencing, plus a missing-context call. */
int c_no_context(void) { return svGetScope() == NULL; }

const char *c_version(void) { return svDpiVersion(); }

/* Thin wrappers so tests can sweep the select functions through the C ABI. */
void c_get_partsel(svBitVecVal *dp, const svBitVecVal *sp, int lsb, int w) { svGetPartselBit(dp, sp, lsb, w); }
void c_put_partsel(svBitVecVal *dp, svBitVecVal s, int lbit, int w) { svPutPartselBit(dp, s, lbit, w); }
void c_get_partsel_l(svLogicVecVal *dp, const svLogicVecVal *sp, int lsb, int w) { svGetPartselLogic(dp, sp, lsb, w); }
void c_put_partsel_l(svLogicVecVal *dp, svLogicVecVal s, int lbit, int w) { svPutPartselLogic(dp, s, lbit, w); }
int c_get_bitsel(const svBitVecVal *sp, int b) { return svGetBitselBit(sp, b); }
void c_put_bitsel(svBitVecVal *dp, int b, int v) { svPutBitselBit(dp, b, (svBit)v); }
int c_get_bitsel_l(const svLogicVecVal *sp, int b) { return svGetBitselLogic(sp, b); }
void c_put_bitsel_l(svLogicVecVal *dp, int b, int v) { svPutBitselLogic(dp, b, (svLogic)v); }
