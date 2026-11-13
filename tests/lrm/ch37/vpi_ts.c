#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static vpiHandle TS(vpiHandle h) { return h ? vpi_handle(vpiTypespec, h) : NULL; }
static vpiHandle EL(vpiHandle h) { return h ? vpi_handle(vpiElemTypespec, h) : NULL; }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return n ? (s && !strcmp(s, n)) : (s == NULL || *s == 0); }
static int cnt(vpiHandle it) { int n = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { n++; vpi_release_handle(c); } return n; }
static int lr(vpiHandle h, int which) { vpiHandle c = h ? vpi_handle(which, h) : NULL; if (!c) return -999; s_vpi_value v; v.format = vpiIntVal; vpi_get_value(c, &v); vpi_release_handle(c); return v.value.integer; }
static int rangeis(vpiHandle h, int idx, int l, int r) { vpiHandle it = vpi_iterate(vpiRange, h), c; int k = 0, ok = 0; if (!it) return 0; while ((c = vpi_scan(it))) { if (k++ == idx) { vpiHandle a = vpi_handle(vpiLeftRange, c), b = vpi_handle(vpiRightRange, c); s_vpi_value va, vb; va.format = vb.format = vpiIntVal; if (a && b) { vpi_get_value(a, &va); vpi_get_value(b, &vb); ok = va.value.integer == l && vb.value.integer == r; } } vpi_release_handle(c); } return ok; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle c1 = V("t.c1"), c0 = V("t.c0"), tt = V("t.tt"), arr = V("t.arr"), us = V("t.us"), ps = V("t.ps"), un = V("t.un"), pa = V("t.pa"), v8 = V("t.v8"), rl = V("t.rl"), i32 = V("t.i32"), str = V("t.str");
  // 37.25 detail 1: colors is an alias of primary_colors; both are enum typespecs.
  vpiHandle h1 = TS(c1), h2 = h1 ? vpi_handle(vpiTypedefAlias, h1) : NULL;
  CHK("37.25.typespec-of-var", h1 != NULL);
  CHK("37.25.alias-type-enum", ty(h1) == vpiEnumTypespec);
  CHK("37.25.alias-name", nameis(h1, "colors"));
  CHK("37.25.typedef-alias-handle", ty(h2) == vpiEnumTypespec && nameis(h2, "primary_colors"));
  CHK("37.25.typedef-alias-of-alias-null", h2 && vpi_handle(vpiTypedefAlias, h2) == NULL);
  CHK("37.25.direct-typedef-name", nameis(TS(c0), "primary_colors"));
  // enum constants (37.25 enum const: name, value)
  vpiHandle it = h2 ? vpi_iterate(vpiEnumConst, h2) : NULL, e; int k = 0, okn = 1, okv = 1; static const char *en[] = {"red", "yellow", "blue"};
  while (it && (e = vpi_scan(it))) { okn &= (k < 3 && nameis(e, en[k])); s_vpi_value v; v.format = vpiIntVal; vpi_get_value(e, &v); okv &= (v.value.integer == k); okn &= (ty(e) == vpiEnumConst); k++; }
  CHK("37.25.enum-const-names", k == 3 && okn);
  CHK("37.25.enum-const-values", k == 3 && okv);
  vpiHandle bt = h2 ? vpi_handle(vpiBaseTypespec, h2) : NULL;
  CHK("37.25.enum-base-typespec", ty(bt) == vpiBitTypespec && lr(bt, vpiLeftRange) == 0 && lr(bt, vpiRightRange) == 2);
  // detail 6: typedef time my_time
  vpiHandle tts = TS(tt), tal = tts ? vpi_handle(vpiTypedefAlias, tts) : NULL;
  CHK("37.25.time-alias-type", ty(tts) == vpiTimeTypespec && nameis(tts, "my_time"));
  CHK("37.25.time-alias-target", ty(tal) == vpiTimeTypespec && nameis(tal, NULL));
  // detail 8: unwinding arr
  vpiHandle a0 = TS(arr), a1 = EL(a0), a2 = EL(a1), a3 = EL(a2), a4 = EL(a3), a5 = EL(a4);
  CHK("37.25.arr-array-typespec", ty(a0) == vpiArrayTypespec && nameis(a0, NULL));
  CHK("37.25.arr-ranges", rangeis(a0, 0, 3, 0) && rangeis(a0, 1, 6, 4) && cnt(vpi_iterate(vpiRange, a0)) == 2);
  CHK("37.25.arr-left-right-range", lr(a0, vpiLeftRange) == 3 && lr(a0, vpiRightRange) == 0);
  CHK("37.25.arr-elem1-unparrtype", ty(a1) == vpiArrayTypespec && nameis(a1, "unparrtype") && lr(a1, vpiLeftRange) == 6);
  CHK("37.25.arr-elem2-parrtype2", ty(a2) == vpiPackedArrayTypespec && nameis(a2, "parrtype2") && rangeis(a2, 0, 2, 1) && rangeis(a2, 1, 1, 3));
  CHK("37.25.arr-elem3-parrtype", ty(a3) == vpiPackedArrayTypespec && nameis(a3, "parrtype") && lr(a3, vpiLeftRange) == 1 && lr(a3, vpiRightRange) == 3);
  CHK("37.25.arr-elem4-struct", ty(a4) == vpiStructTypespec && nameis(a4, "ps_t"));
  CHK("37.25.arr-elem5-null", a5 == NULL && a4 != NULL);
  // detail 3/4: struct typespec members
  vpiHandle ut = TS(us), mi = ut ? vpi_iterate(vpiTypespecMember, ut) : NULL, m; k = 0; okn = 1; int okt = 1; static const char *mn[] = {"ia", "lb"}; static const int mt[] = {vpiIntTypespec, vpiLogicTypespec};
  while (mi && (m = vpi_scan(mi))) { okn &= (k < 2 && nameis(m, mn[k])); vpiHandle t = vpi_handle(vpiTypespec, m); okt &= (k < 2 && ty(t) == mt[k]); okn &= (ty(m) == vpiTypespecMember); k++; }
  CHK("37.25.struct-typespec", ty(ut) == vpiStructTypespec && nameis(ut, "us_t"));
  CHK("37.25.typespec-member-names", k == 2 && okn);
  CHK("37.25.typespec-member-typespec", k == 2 && okt);
  CHK("37.25.struct-packed-prop", vpi_get(vpiPacked, TS(ps)) == 1 && vpi_get(vpiPacked, ut) == 0);
  vpiHandle unt = TS(un);
  CHK("37.25.union-typespec", ty(unt) == vpiUnionTypespec && vpi_get(vpiPacked, unt) == 1 && vpi_get(vpiTagged, unt) == 0 && cnt(vpi_iterate(vpiTypespecMember, unt)) == 2);
  // detail 8/9/10 on logic [3:0][7:0]
  vpiHandle p0 = TS(pa), p1 = EL(p0), p2 = EL(p1), p3 = EL(p2);
  CHK("37.25.logic-typespec", ty(p0) == vpiLogicTypespec && nameis(p0, NULL) && vpi_get(vpiVector, p0) == 1);
  CHK("37.25.logic-ranges", rangeis(p0, 0, 3, 0) && rangeis(p0, 1, 7, 0) && lr(p0, vpiLeftRange) == 3 && lr(p0, vpiRightRange) == 0);
  CHK("37.25.logic-elem-unwind", ty(p1) == vpiLogicTypespec && lr(p1, vpiLeftRange) == 7 && ty(p2) == vpiLogicTypespec && p3 == NULL);
  CHK("37.25.logic-no-range-has-no-range", p2 && vpi_get(vpiVector, p2) == 0 && lr(p2, vpiLeftRange) == -999 && vpi_iterate(vpiRange, p2) == NULL);
  CHK("37.25.builtin-names-null", nameis(TS(v8), NULL) && nameis(TS(i32), NULL) && nameis(TS(rl), NULL));
  CHK("37.25.builtin-types", ty(TS(v8)) == vpiLogicTypespec && ty(TS(i32)) == vpiIntTypespec && ty(TS(rl)) == vpiRealTypespec && ty(TS(str)) == vpiStringTypespec);
  // vpiTypedef iteration of the module (37.10 detail: typedefs declared in the instance)
  vpiHandle t = V("t"), ti = vpi_iterate(vpiTypedef, t), td; int found = 0, total = 0;
  while (ti && (td = vpi_scan(ti))) { total++; const char *n = vpi_get_str(vpiName, td); if (n && !strcmp(n, "primary_colors")) found |= 1; if (n && !strcmp(n, "us_t")) found |= 2; if (n && !strcmp(n, "unparrtype")) found |= 4; }
  CHK("37.12.typedef-iteration", found == 7 && total == 9);
  // 37.22 detail 1/2 and 37.25 details 2 and 10: dynamic dimensions give empty ranges and array types
  vpiHandle dts = TS(V("t.da")), ats = TS(V("t.aa")), qts = TS(V("t.qq"));
  CHK("37.25.dynamic-array-type", ty(dts) == vpiArrayTypespec && vpi_get(vpiArrayType, dts) == vpiDynamicArray && vpi_get(vpiArrayType, ats) == vpiAssocArray && vpi_get(vpiArrayType, qts) == vpiQueueArray);
  vpiHandle dr = dts ? vpi_iterate(vpiRange, dts) : NULL, drh = dr ? vpi_scan(dr) : NULL;
  CHK("37.22.empty-range-size-zero", drh && vpi_get(vpiSize, drh) == 0 && vpi_handle(vpiLeftRange, drh) == NULL && vpi_handle(vpiRightRange, drh) == NULL);
  CHK("37.25.dynamic-left-range-null", lr(dts, vpiLeftRange) == -999);
  vpiHandle ix = ats ? vpi_handle(vpiIndexTypespec, ats) : NULL;
  CHK("37.25.assoc-index-typespec", ty(ix) == vpiStringTypespec);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};
