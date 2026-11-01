/* SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0 */
/* The C-variadic part of the VPI (`vpi_user.h`); everything else is Rust. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

extern int carc_vpi_print(const char *text);
extern int carc_vpi_mcd_print(unsigned mcd, const char *text);
extern int carc_vpi_control_impl(int operation);

static char *carc_vformat(const char *fmt, va_list ap) {
    va_list ap2;
    va_copy(ap2, ap);
    int n = vsnprintf(NULL, 0, fmt, ap2);
    va_end(ap2);
    if (n < 0)
        return NULL;
    char *buf = (char *)malloc((size_t)n + 1);
    if (!buf)
        return NULL;
    vsnprintf(buf, (size_t)n + 1, fmt, ap);
    return buf;
}

int vpi_vprintf(char *fmt, va_list ap) {
    char *buf = carc_vformat(fmt, ap);
    if (!buf)
        return 0;
    int n = carc_vpi_print(buf);
    free(buf);
    return n;
}

int vpi_printf(char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int n = vpi_vprintf(fmt, ap);
    va_end(ap);
    return n;
}

int vpi_mcd_vprintf(unsigned mcd, char *fmt, va_list ap) {
    char *buf = carc_vformat(fmt, ap);
    if (!buf)
        return 0;
    int n = carc_vpi_mcd_print(mcd, buf);
    free(buf);
    return n;
}

int vpi_mcd_printf(unsigned mcd, char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int n = vpi_mcd_vprintf(mcd, fmt, ap);
    va_end(ap);
    return n;
}

/* `vpi_control(operation, ...)`: Verilator reads no extra arguments. */
int vpi_control(int operation, ...) { return carc_vpi_control_impl(operation); }

extern void carc_vpi_unimp(const char *name);

/* `vpi_handle_multi` is variadic in `vpi_user.h`; Verilator reports it unsupported. */
void *vpi_handle_multi(int type, void *ref1, void *ref2, ...) {
    (void)type; (void)ref1; (void)ref2;
    carc_vpi_unimp("vpi_handle_multi");
    return (void *)0;
}

/* Referenced from Rust so the linker keeps this object and its exports. */
int carc_vpi_shim_anchor(void) {
    return (int)(sizeof(&vpi_printf) + sizeof(&vpi_vprintf) + sizeof(&vpi_mcd_printf) +
                 sizeof(&vpi_mcd_vprintf) + sizeof(&vpi_control) + sizeof(&vpi_handle_multi));
}
