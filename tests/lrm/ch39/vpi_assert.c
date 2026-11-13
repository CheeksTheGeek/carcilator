#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle V(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int nameis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiName, h) : NULL; return n ? (s && !strcmp(s, n)) : (s == NULL || *s == 0); }
static int cnt(vpiHandle it) { int n = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { n++; vpi_release_handle(c); } return n; }
static int has(vpiHandle it, const char *name, int type) { int f = 0; vpiHandle c; if (!it) return 0; while ((c = vpi_scan(it))) { const char *n = vpi_get_str(vpiName, c); if (n && !strcmp(n, name) && (type < 0 || vpi_get(vpiType, c) == type)) f = 1; vpi_release_handle(c); } return f; }
// event counters: index by reason - 606
static int n_as1[64], n_as2[64], n_as3[64], n_cv1[64];
static int sys_init, sys_on, sys_off, fail_info_ok = 0, fail_time = -1, vacuous_obj_ok = 1;
static vpiHandle as1, as2, as3, cv1;
static PLI_INT32 on_event(PLI_INT32 reason, p_vpi_time t, vpiHandle a, p_vpi_attempt_info info, PLI_BYTE8 *ud) {
  int *tab = (int *)ud;
  if (reason >= 606 && reason < 606 + 64) tab[reason - 606]++;
  if (reason == cbAssertionFailure && fail_time < 0 && a == as1 || (reason == cbAssertionFailure && fail_time < 0 && vpi_compare_objects(a, as1))) {
    fail_time = t->low;
    fail_info_ok = info != NULL && info->attemptStartTime.low == t->low;
  }
  if (reason == cbAssertionVacuousSuccess && !vpi_compare_objects(a, as2)) vacuous_obj_ok = 0;
  return 0;
}
static PLI_INT32 on_sys(p_cb_data d) {
  if (d->reason == cbAssertionSysInitialized) sys_init++;
  if (d->reason == cbAssertionSysOn) sys_on++;
  if (d->reason == cbAssertionSysOff) sys_off++;
  return 0;
}
static PLI_INT32 step10(p_cb_data d) {
  CHK("39.5.disable-assertion", vpi_control(vpiAssertionDisable, as1) == 1);
  CHK("39.5.sys-off", vpi_control(vpiAssertionSysOff, NULL) == 1);
  return 0;
}
static PLI_INT32 step20(p_cb_data d) {
  CHK("39.5.enable-assertion", vpi_control(vpiAssertionEnable, as1) == 1);
  CHK("39.5.sys-on", vpi_control(vpiAssertionSysOn, NULL) == 1);
  CHK("39.5.disable-fail-action", vpi_control(vpiAssertionDisableFailAction, as1) == 1);
  return 0;
}
static PLI_INT32 step27(p_cb_data d) {
  CHK("39.5.reset-assertion", vpi_control(vpiAssertionReset, as1) == 1);
  s_vpi_time st; st.type = vpiSimTime; st.high = 0; st.low = 5;
  CHK("39.5.kill-assertion-attempt", vpi_control(vpiAssertionKill, as1, &st) == 1);
  CHK("39.5.control-rejects-non-assertion", vpi_control(vpiAssertionDisable, V("t")) == 0);
  return 0;
}
static PLI_INT32 after(vpiHandle *h, int delay, PLI_INT32 (*f)(p_cb_data)) {
  s_cb_data cb; s_vpi_time tm; memset(&cb, 0, sizeof cb); memset(&tm, 0, sizeof tm);
  tm.type = vpiSimTime; tm.low = delay; cb.reason = cbAfterDelay; cb.cb_rtn = f; cb.time = &tm;
  return vpi_register_cb(&cb) != NULL;
}
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle t = V("t");
  // 39.3.1 a, b, c, d
  CHK("39.3.iterate-null-all-assertions", cnt(vpi_iterate(vpiAssertion, NULL)) == 5 && has(vpi_iterate(vpiAssertion, NULL), "as1", vpiAssert));
  CHK("39.3.iterate-instance", cnt(vpi_iterate(vpiAssertion, t)) == 5);
  as1 = V("t.as1"); cv1 = V("t.cv1"); as2 = V("t.as2"); as3 = V("t.as3");
  CHK("39.3.by-name", ty(as1) == vpiAssert && ty(cv1) == vpiCover);
  vpiHandle it = vpi_iterate(vpiAssertion, NULL), c; int covers = 0;
  while (it && (c = vpi_scan(it))) { if (vpi_get(vpiType, c) == vpiCover) covers++; vpi_release_handle(c); }
  CHK("39.3.filter-by-type", covers == 1);
  // 39.3.2 static information
  CHK("39.3.static-name-and-instance", nameis(as1, "as1") && as1 && ty(vpi_handle(vpiInstance, as1)) == vpiModule && nameis(vpi_handle(vpiInstance, as1), "t"));
  CHK("39.3.static-module-definition", as1 && vpi_handle(vpiInstance, as1) && !strcmp(vpi_get_str(vpiDefName, vpi_handle(vpiInstance, as1)), "t"));
  CHK("39.3.static-source-line", as1 && vpi_get(vpiLineNo, as1) == 4);
  CHK("39.3.unnamed-not-by-name", V("t.") == NULL);
  // 39.4.2: vpi_register_assertion_cb
  vpiHandle h[16]; int k = 0;
  int reasons[] = {cbAssertionStart, cbAssertionSuccess, cbAssertionFailure, cbAssertionVacuousSuccess, cbAssertionDisable, cbAssertionEnable, cbAssertionReset, cbAssertionKill, cbAssertionDisableFailAction};
  int ok = 1;
  for (int i = 0; i < 9; i++) {
    h[k] = vpi_register_assertion_cb(as1, reasons[i], on_event, (PLI_BYTE8 *)n_as1); ok &= h[k] != NULL; k++;
  }
  ok &= vpi_register_assertion_cb(as2, cbAssertionVacuousSuccess, on_event, (PLI_BYTE8 *)n_as2) != NULL;
  ok &= vpi_register_assertion_cb(as2, cbAssertionStart, on_event, (PLI_BYTE8 *)n_as2) != NULL;
  ok &= vpi_register_assertion_cb(as3, cbAssertionSuccess, on_event, (PLI_BYTE8 *)n_as3) != NULL;
  ok &= vpi_register_assertion_cb(cv1, cbAssertionSuccess, on_event, (PLI_BYTE8 *)n_cv1) != NULL;
  CHK("39.4.assertion-callbacks-registered", ok);
  CHK("39.4.register-on-non-assertion-is-null", vpi_register_assertion_cb(t, cbAssertionStart, on_event, NULL) == NULL);
  vpiHandle rm = vpi_register_assertion_cb(as3, cbAssertionStart, on_event, (PLI_BYTE8 *)n_as3);
  CHK("39.4.assertion-callback-removable", rm && vpi_remove_cb(rm) == 1);
  after(NULL, 10, step10); after(NULL, 20, step20); after(NULL, 27, step27);
  return 0;
}
static PLI_INT32 fin(p_cb_data d) {
  int S = cbAssertionStart - 606, SU = cbAssertionSuccess - 606, F = cbAssertionFailure - 606, VAC = cbAssertionVacuousSuccess - 606;
  CHK("39.4.start-callback-per-attempt", n_as1[S] == 2);
  CHK("39.4.failure-callback-per-failed-attempt", n_as1[F] == 2);
  CHK("39.4.failure-attempt-info", fail_time == 5 && fail_info_ok);
  CHK("39.4.cover-success-callback", n_cv1[SU] == 2);
  CHK("39.4.vacuous-success-callback", n_as2[VAC] == 2 && vacuous_obj_ok);
  CHK("39.4.nonvacuous-success-callback", n_as3[SU] == 2);
  CHK("39.4.no-vacuous-for-nonvacuous", n_as3[VAC] == 0 && n_as1[SU] == 0);
  CHK("39.4.start-callback-other-assertion", n_as2[S] == 2);
  CHK("39.5.disable-callback", n_as1[cbAssertionDisable - 606] == 1);
  CHK("39.5.enable-callback", n_as1[cbAssertionEnable - 606] == 1);
  CHK("39.5.disable-fail-action-callback", n_as1[cbAssertionDisableFailAction - 606] == 1);
  CHK("39.5.reset-callback", n_as1[cbAssertionReset - 606] == 1);
  CHK("39.5.kill-callback", n_as1[cbAssertionKill - 606] == 1);
  vpiHandle fa = V("t.fa_cnt"); s_vpi_value v; v.format = vpiIntVal; if (fa) vpi_get_value(fa, &v);
  CHK("39.5.fail-action-disabled", fa && v.value.integer == 1);
  CHK("39.4.sys-initialized-callback", sys_init == 1);
  CHK("39.4.sys-on-callback", sys_on == 2);
  CHK("39.4.sys-off-callback", sys_off == 1);
  return 0;
}
static void reg(void) {
  s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb);
  s_cb_data e = {0}; e.reason = cbEndOfSimulation; e.cb_rtn = fin; vpi_register_cb(&e);
  s_cb_data s = {0}; s.cb_rtn = on_sys;
  s.reason = cbAssertionSysInitialized; vpi_register_cb(&s);
  s.reason = cbAssertionSysOn; vpi_register_cb(&s);
  s.reason = cbAssertionSysOff; vpi_register_cb(&s);
}
void (*vlog_startup_routines[])(void) = {reg, 0};
