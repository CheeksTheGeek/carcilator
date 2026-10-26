#include <string.h>
int str_len(const char* s) { return (int)strlen(s); }
int str_sum(const char* s) { int t = 0; for (; *s; s++) t += *s; return t; }
