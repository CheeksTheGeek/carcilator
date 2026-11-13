#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int lrv(vpiHandle h, int which) { vpiHandle c = h ? vpi_handle(which, h) : NULL; if (!c) return -999; s_vpi_value v; v.format = vpiIntVal; vpi_get_value(c, &v); vpi_release_handle(c); return v.value.integer; }
static vpiHandle nth(vpiHandle it, int k) { vpiHandle c, r = NULL; int i = 0; if (!it) return NULL; while ((c = vpi_scan(it))) { if (i++ == k) r = c; else vpi_release_handle(c); } return r; }
static int lr(vpiHandle h, int l, int r) { return lrv(h, vpiLeftRange) == l && lrv(h, vpiRightRange) == r; }
static int rng(vpiHandle h, int k, int l, int r) { vpiHandle g = nth(h ? vpi_iterate(vpiRange, h) : NULL, k); return g && lr(g, l, r); }
static PLI_INT32 probe(p_cb_data d) {
  // 37.11 detail: the range of an instance array is its declared range, left bound first.
  CHK("37.11.instance-array-declared-descending", lr(V("t.ld"), 1, 0) && rng(V("t.ld"), 0, 1, 0));
  // 37.17/37.18/37.19: variables, nets, arrays
  CHK("37.18.packed-ascending-range", lr(V("t.asc"), 0, 3));
  CHK("37.18.unpacked-array-range", rng(V("t.mid"), 0, 3, 1));
  CHK("37.18.array-var-lr", lr(V("t.mid"), 3, 1));
  CHK("37.18.two-dims", rng(V("t.two"), 0, 4, 3) && rng(V("t.two"), 1, 1, 0));
  CHK("37.17.net-ascending", lr(V("t.nw"), 0, 2));
  CHK("37.17.net-array-range", lr(V("t.nd"), 2, 1));
  CHK("37.27.event-array-range", lr(V("t.ev"), 1, 0) && rng(V("t.ev"), 0, 1, 0));
  // 37.25 typespecs
  vpiHandle ts = V("t.vt") ? vpi_handle(vpiTypespec, V("t.vt")) : NULL;
  CHK("37.25.typedef-ascending", ts && rng(ts, 0, 0, 2));
  vpiHandle us = V("t.vu") ? vpi_handle(vpiTypespec, V("t.vu")) : NULL;
  CHK("37.25.unpacked-typedef-range", us && rng(us, 0, 3, 1));
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};
