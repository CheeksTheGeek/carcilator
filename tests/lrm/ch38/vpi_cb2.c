#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static unsigned now(void) { s_vpi_time t; t.type = vpiSimTime; vpi_get_time(NULL, &t); return t.low; }
static int geti(const char *n) { s_vpi_value v; v.format = vpiIntVal; vpi_get_value(vpi_handle_by_name((char *)n, 0), &v); return v.value.integer; }
static int seq, comp_seq = -1, comp_t = -1, start_seq = -1, n_comp, n_err, err_level = -1, n_sim5, a_at5 = -1, q_at5 = -1, n_nba, a_nba = -1, q_nba = -1, nba_t = -1;
static PLI_INT32 comp_cb(p_cb_data d) { n_comp++; comp_seq = seq++; comp_t = now(); return 0; }
static PLI_INT32 nba_cb(p_cb_data d) { n_nba++; nba_t = now(); a_nba = geti("t.a"); q_nba = geti("t.q"); return 0; }
static PLI_INT32 sim5_cb(p_cb_data d) {
  n_sim5++; a_at5 = geti("t.a"); q_at5 = geti("t.q");
  s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbNBASynch; cb.cb_rtn = nba_cb; vpi_register_cb(&cb);
  return 0;
}
static int n_sv; static char sv_val[16]; static unsigned sv_t;
static PLI_INT32 sv_cb(p_cb_data d) { n_sv++; sv_t = now(); if (d->value && d->value->format == vpiStringVal) strncpy(sv_val, d->value->value.str, 15); return 0; }
static PLI_INT32 err_cb(p_cb_data d) { n_err++; s_vpi_error_info e; err_level = vpi_chk_error(&e); return 0; }
static PLI_INT32 start_cb(p_cb_data d) {
  start_seq = seq++;
  s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbError; cb.cb_rtn = err_cb; vpi_register_cb(&cb);
  s_vpi_value v; v.format = vpiIntVal; v.value.integer = 1;
  { s_cb_data c; s_vpi_value cv; memset(&c, 0, sizeof c); cv.format = vpiStringVal; c.reason = cbValueChange; c.cb_rtn = sv_cb; c.obj = vpi_handle_by_name("t.s", 0); c.value = &cv; vpi_register_cb(&c); }
  vpi_put_value(vpi_handle(vpiLeftRange, vpi_handle_by_name("t.a", 0)), &v, NULL, vpiNoDelay); /* a constant: a warning */
  return 0;
}
static PLI_INT32 end_cb(p_cb_data d) {
  CHK("38.36.end-of-compile-before-start-of-simulation", n_comp == 1 && comp_seq == 0 && start_seq == 1 && comp_t == 0);
  CHK("38.36.at-start-of-sim-time-before-activity", n_sim5 == 1 && a_at5 == 0 && q_at5 == 0);
  CHK("38.36.nba-synch-after-nonblocking-update", n_nba == 1 && nba_t == 5 && q_nba == 1 && a_nba == 7);
  CHK("38.36.error-callback-fires-on-vpi-error", n_err == 1 && err_level >= vpiWarning);
  CHK("38.36.value-change-on-string-variable", n_sv == 1 && sv_t == 8 && strcmp(sv_val, "bcd") == 0);
  return 0;
}
static void reg(void) {
  s_cb_data cb; memset(&cb, 0, sizeof cb);
  cb.reason = cbEndOfCompile; cb.cb_rtn = comp_cb; vpi_register_cb(&cb);
  cb.reason = cbStartOfSimulation; cb.cb_rtn = start_cb; vpi_register_cb(&cb);
  cb.reason = cbEndOfSimulation; cb.cb_rtn = end_cb; vpi_register_cb(&cb);
  s_vpi_time t; t.type = vpiSimTime; t.high = 0; t.low = 5;
  cb.reason = cbAtStartOfSimTime; cb.time = &t; cb.cb_rtn = sim5_cb; vpi_register_cb(&cb);
}
void (*vlog_startup_routines[])(void) = {reg, 0};
