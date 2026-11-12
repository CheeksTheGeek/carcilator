#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle H(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static unsigned now(void) { s_vpi_time t; t.type = vpiSimTime; vpi_get_time(NULL, &t); return t.low; }
static int seq = 0;
static int n_start, start_seq, start_t = -1, n_vc, vc_t[8], vc_ok = 1, n_after5, after5_t = -1, n_rw, rw_seq, n_ro, ro_seq, ro_b = -1, n_next, next_t = -1, n_removed;
static int end_t = -1, n_end, end_seq, fin_cb_t = -1, scaled_ok = 0;
static PLI_INT32 start_cb(p_cb_data d) { n_start++; start_seq = seq++; start_t = now(); return 0; }
static PLI_INT32 vc_cb(p_cb_data d) {
  if (n_vc < 8) vc_t[n_vc] = now();
  if (!d->value || d->value->format != vpiBinStrVal) vc_ok = 0;
  else if (n_vc == 0 && strcmp(d->value->value.str, "0101") != 0) vc_ok = 0;
  else if (n_vc == 1 && strcmp(d->value->value.str, "1001") != 0) vc_ok = 0;
  else if (n_vc == 2 && strcmp(d->value->value.str, "0110") != 0) vc_ok = 0;
  n_vc++; return 0;
}
static PLI_INT32 removed_cb(p_cb_data d) { n_removed++; return 0; }
static PLI_INT32 rw_cb(p_cb_data d) {
  n_rw++; rw_seq = seq++;
  s_vpi_value v; v.format = vpiIntVal; v.value.integer = 9;
  vpi_put_value(H("t.a"), &v, NULL, vpiNoDelay);
  return 0;
}
static PLI_INT32 ro_cb(p_cb_data d) {
  n_ro++; ro_seq = seq++;
  s_vpi_value v; v.format = vpiIntVal; vpi_get_value(H("t.b"), &v); ro_b = v.value.integer;
  return 0;
}
static PLI_INT32 next_cb(p_cb_data d) { n_next++; next_t = now(); return 0; }
static PLI_INT32 fin_cb(p_cb_data d) { fin_cb_t = now(); vpi_control(vpiFinish, 1); return 0; }
static void reg_after(int delay, PLI_INT32 (*f)(p_cb_data)) {
  s_cb_data cb; memset(&cb, 0, sizeof cb); s_vpi_time t; t.type = vpiSimTime; t.high = 0; t.low = delay;
  cb.reason = cbAfterDelay; cb.time = &t; cb.cb_rtn = f; vpiHandle h = vpi_register_cb(&cb); (void)h;
}
static void reg_reason(int reason, PLI_INT32 (*f)(p_cb_data)) {
  s_cb_data cb; memset(&cb, 0, sizeof cb); s_vpi_time t; t.type = vpiSimTime; t.high = 0; t.low = 0; cb.reason = reason; cb.time = &t; cb.cb_rtn = f; vpi_register_cb(&cb);
}
static PLI_INT32 at5(p_cb_data d) {
  n_after5++; after5_t = now();
  reg_reason(cbReadOnlySynch, ro_cb);   /* registered first on purpose: RW still precedes RO */
  reg_reason(cbReadWriteSynch, rw_cb);
  reg_reason(cbNextSimTime, next_cb);
  s_vpi_time t; t.type = vpiScaledRealTime; vpi_get_time(H("t"), &t);
  scaled_ok = (t.real == 5.0);
  return 0;
}
static PLI_INT32 end_cb(p_cb_data d) {
  n_end++; end_seq = seq++; end_t = now();
  CHK("38.36.start-once-at-time-0", n_start == 1 && start_t == 0 && start_seq == 0);
  CHK("38.36.value-change-fires-on-change-only", n_vc == 3 && vc_t[0] == 3 && vc_t[1] == 5 && vc_t[2] == 8);
  CHK("38.36.value-change-value-format", vc_ok);
  CHK("38.36.after-delay-fires-once-at-delay", n_after5 == 1 && after5_t == 5);
  CHK("38.39.removed-callback-never-fires", n_removed == 0);
  CHK("38.36.readwrite-synch-fires-once", n_rw == 1);
  CHK("38.36.readonly-synch-after-readwrite", n_ro == 1 && ro_seq > rw_seq);
  CHK("38.36.readonly-sees-reevaluated-comb", ro_b == 10);
  CHK("38.36.next-sim-time-is-next-time-step", n_next == 1 && next_t == 7);
  CHK("38.13.scaled-real-time", scaled_ok);
  CHK("38.4.control-finish-stops-simulation", fin_cb_t == 12 && end_t == 12);
  CHK("38.36.end-of-simulation-once-last", n_end == 1 && end_seq == seq - 1);
  return 0;
}
static PLI_INT32 probe(p_cb_data d) {
  s_vpi_vlog_info info;
  CHK("38.17.vlog-info", vpi_get_vlog_info(&info) && info.product && info.version);
  s_cb_data cb; memset(&cb, 0, sizeof cb);
  s_vpi_value val; val.format = vpiBinStrVal; s_vpi_time t; t.type = vpiSimTime;
  cb.reason = cbValueChange; cb.cb_rtn = vc_cb; cb.obj = H("t.a"); cb.value = &val; cb.time = &t; vpi_register_cb(&cb);
  reg_after(5, at5);
  s_cb_data rm; memset(&rm, 0, sizeof rm); s_vpi_time t2; t2.type = vpiSimTime; t2.high = 0; t2.low = 6;
  rm.reason = cbAfterDelay; rm.time = &t2; rm.cb_rtn = removed_cb; vpiHandle h = vpi_register_cb(&rm);
  CHK("38.39.remove-cb-returns-1", h && vpi_remove_cb(h) == 1);
  reg_after(12, fin_cb);
  CHK("38.3.compare-objects", vpi_compare_objects(H("t.a"), H("t.a")) == 1 && vpi_compare_objects(H("t.a"), H("t.b")) == 0);
  CHK("38.7.get64", vpi_get64(vpiSize, H("t.a")) == 4);
  { s_cb_data c2; memset(&c2, 0, sizeof c2); s_vpi_time t3; t3.type = vpiSimTime; t3.high = 0; t3.low = 20;
    c2.reason = cbAfterDelay; c2.time = &t3; c2.cb_rtn = removed_cb; vpiHandle ch = vpi_register_cb(&c2);
    s_cb_data got; memset(&got, 0, sizeof got); vpi_get_cb_info(ch, &got);
    CHK("38.8.get-cb-info", got.reason == cbAfterDelay && got.cb_rtn == removed_cb);
    vpi_remove_cb(ch); }
  return 0;
}
static PLI_INT32 start_all(p_cb_data d) { start_cb(d); probe(d); return 0; }
static void reg(void) {
  s_cb_data cb; memset(&cb, 0, sizeof cb);
  cb.reason = cbStartOfSimulation; cb.cb_rtn = start_all; vpi_register_cb(&cb);
  cb.reason = cbEndOfSimulation; cb.cb_rtn = end_cb; vpi_register_cb(&cb);
}
void (*vlog_startup_routines[])(void) = {reg, 0};
