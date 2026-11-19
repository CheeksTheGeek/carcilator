#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <stdarg.h>
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int vp(const char *fmt, ...) { va_list ap; va_start(ap, fmt); int n = vpi_vprintf((char *)fmt, ap); va_end(ap); return n; }
static int mvp(unsigned mcd, const char *fmt, ...) { va_list ap; va_start(ap, fmt); int n = vpi_mcd_vprintf(mcd, (char *)fmt, ap); va_end(ap); return n; }
static PLI_INT32 probe(p_cb_data d) {
  const char *line = "PASS 38.41.vprintf-prints 7 abc\n";
  int n = vp("PASS %s %d %s\n", "38.41.vprintf-prints", 7, "abc");
  CHK("38.41.vprintf-count", n == (int)strlen(line));
  n = mvp(1, "PASS %s\n", "38.29.mcd-vprintf-stdout");
  CHK("38.29.mcd-vprintf-count", n == (int)strlen("PASS 38.29.mcd-vprintf-stdout\n"));
  PLI_UINT32 m = vpi_mcd_open("vpi_vprintf_out.txt");
  CHK("38.29.mcd-open-file", m != 0);
  mvp(m, "value=%d\n", 42);
  vpi_mcd_close(m);
  char buf[64] = {0};
  FILE *f = fopen("vpi_vprintf_out.txt", "r");
  if (f) { if (!fgets(buf, sizeof buf, f)) buf[0] = 0; fclose(f); }
  CHK("38.29.mcd-vprintf-file", !strcmp(buf, "value=42\n"));
  vpiHandle top = vpi_handle_by_name("t", 0);
  CHK("38.4.set-interactive-scope", vpi_control(vpiSetInteractiveScope, top) == 1);
  CHK("38.4.set-interactive-scope-nonscope", vpi_control(vpiSetInteractiveScope, (vpiHandle)0) == 0);
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = { reg, 0 };
