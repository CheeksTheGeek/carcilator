#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle H(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int iv(vpiHandle h) { s_vpi_value x; x.format = vpiIntVal; vpi_get_value(h, &x); return x.value.integer; }
static int count(vpiHandle it) { int n = 0; vpiHandle h; if (!it) return 0; while ((h = vpi_scan(it))) { n++; vpi_free_object(h); } return n; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle ps = H("t.ps"), pu = H("t.pu"), ns = H("t.ns"), pa = H("t.pa"), pv = H("t.pv");
  CHK("37.26.packed-struct-var-type", ps && vpi_get(vpiType, ps) == vpiStructVar);
  CHK("37.26.packed-struct-packed-property", ps && vpi_get(vpiPacked, ps) == 1);
  CHK("37.26.packed-struct-size", ps && vpi_get(vpiSize, ps) == 8);
  CHK("37.26.packed-struct-whole-value", ps && iv(ps) == 0xA5);
  CHK("37.26.packed-union-var-type", pu && vpi_get(vpiType, pu) == vpiUnionVar && vpi_get(vpiPacked, pu) == 1);
  vpiHandle it = ps ? vpi_iterate(vpiMember, ps) : NULL;
  vpiHandle m1 = it ? vpi_scan(it) : NULL, m2 = it ? vpi_scan(it) : NULL;
  CHK("37.26.packed-struct-member-count", m1 && m2 && (it ? vpi_scan(it) == NULL : 0));
  CHK("37.26.packed-struct-member-names", m1 && m2 && !strcmp(vpi_get_str(vpiName, m1), "hi") && !strcmp(vpi_get_str(vpiName, m2), "lo"));
  CHK("37.26.packed-struct-member-values", m1 && m2 && iv(m1) == 0xA && iv(m2) == 5);
  CHK("37.26.packed-struct-member-size", m1 && vpi_get(vpiSize, m1) == 4);
  CHK("37.26.packed-struct-member-fullname", m1 && !strcmp(vpi_get_str(vpiFullName, m1), "t.ps.hi"));
  { vpiHandle lo = H("t.ps.lo"); s_vpi_value v; v.format = vpiIntVal; v.value.integer = 3; if (lo) vpi_put_value(lo, &v, NULL, vpiNoDelay);
    CHK("37.26.packed-struct-member-put", lo && iv(ps) == 0xA3 && iv(lo) == 3); }
  CHK("37.26.packed-union-members", count(vpi_iterate(vpiMember, pu)) == 2);
  { vpiHandle w = H("t.pu.w"), p = H("t.pu.p");
    CHK("37.26.packed-union-member-values", w && p && iv(w) == 0x3c && iv(p) == 0x3c);
    CHK("37.26.packed-union-member-struct", p && vpi_get(vpiType, p) == vpiStructVar); }
  { vpiHandle a = H("t.ns.a"), b = H("t.ns.b"), ah = H("t.ns.a.hi");
    CHK("37.26.nested-struct-member-type", a && vpi_get(vpiType, a) == vpiStructVar);
    CHK("37.26.nested-struct-values", a && b && ah && iv(a) == 0x5a && iv(b) == 3 && iv(ah) == 5);
    CHK("37.26.nested-struct-members", a && count(vpi_iterate(vpiMember, a)) == 2); }
  CHK("37.18.packed-array-var-type", pa && vpi_get(vpiType, pa) == vpiPackedArrayVar);
  CHK("37.18.packed-array-packed-property", pa && vpi_get(vpiPacked, pa) == 1);
  CHK("37.18.packed-array-size-is-bits", pa && vpi_get(vpiSize, pa) == 48);
  { vpiHandle e = pa ? vpi_iterate(vpiElement, pa) : NULL; vpiHandle e0 = e ? vpi_scan(e) : NULL, e1 = e ? vpi_scan(e) : NULL;
    CHK("37.18.element-one-dimension-at-a-time", e0 && e1 && vpi_get(vpiType, e0) == vpiPackedArrayVar && vpi_get(vpiSize, e0) == 24 && (e ? vpi_scan(e) == NULL : 0));
    vpiHandle l = e0 ? vpi_iterate(vpiElement, e0) : NULL; int n = 0, structs = 1; vpiHandle x;
    while (l && (x = vpi_scan(l))) { n++; if (vpi_get(vpiType, x) != vpiStructVar) structs = 0; vpi_free_object(x); }
    CHK("37.18.element-leaf-struct-vars", n == 3 && structs);
    vpiHandle e1it = e0 ? vpi_iterate(vpiElement, e0) : NULL; vpiHandle top = e1it ? vpi_scan(e1it) : NULL;
    /* pa[1] is the first element; its elements come as [2], [1], [0] (declared range [2:0], left first) */
    CHK("37.18.element-leaf-value", top && iv(top) == 0x77); }
  CHK("37.17.plain-packed-2d-stays-reg", pv && vpi_get(vpiType, pv) == vpiReg);
  return 0;
}
static void reg(void) { s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbEndOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};
