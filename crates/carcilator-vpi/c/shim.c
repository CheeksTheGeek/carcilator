/* SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0 */
/* The C-variadic part of the VPI (`vpi_user.h`); everything else is Rust. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

extern int carc_vpi_print(const char *text);
extern int carc_vpi_mcd_print(unsigned mcd, const char *text);
extern int carc_vpi_control_impl(int operation, void *a1, void *a2, int a3);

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

/* `vpi_control(operation, ...)`: only the assertion controls (39.5, operations 620-648 except the
 * step constant 626) take arguments: an assertion or scope handle, and for vpiAssertionKill and the
 * step controls an attempt start time and a step mode. */
int vpi_control(int operation, ...) {
    va_list ap;
    void *a1 = 0, *a2 = 0;
    int a3 = 0;
    va_start(ap, operation);
    /* vpiSetInteractiveScope takes the scope handle (38.4). */
    if (operation == 69)
        a1 = va_arg(ap, void *);
    else if (operation >= 620 && operation <= 648 && operation != 626) {
        a1 = va_arg(ap, void *);
        if (operation == 623 || operation == 624 || operation == 625) {
            a2 = va_arg(ap, void *);
            if (operation == 624)
                a3 = va_arg(ap, int);
        }
    }
    va_end(ap);
    return carc_vpi_control_impl(operation, a1, a2, a3);
}

extern void carc_vpi_unimp(const char *name);
extern void *carc_vpi_handle_multi(int type, void *ref1, void *ref2);

/* `vpi_handle_multi` is variadic in `vpi_user.h`; the only form the standard defines is
 * `vpi_handle_multi(vpiInterModPath, port1, port2)` (38.22), so the tail is not read. */
void *vpi_handle_multi(int type, void *ref1, void *ref2, ...) {
    return carc_vpi_handle_multi(type, ref1, ref2);
}

/* Referenced from Rust so the linker keeps this object and its exports. */
int carc_vpi_shim_anchor(void) {
    return (int)(sizeof(&vpi_printf) + sizeof(&vpi_vprintf) + sizeof(&vpi_mcd_printf) +
                 sizeof(&vpi_mcd_vprintf) + sizeof(&vpi_control) + sizeof(&vpi_handle_multi));
}
