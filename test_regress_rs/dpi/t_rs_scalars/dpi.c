#include <stdio.h>
#include "svdpi.h"
char f_byte(char a) { return a * 2; }
short f_short(short a) { return a - 1; }
int f_int(int a, int b) { return a + b; }
long long f_long(long long a) { return a + 7; }
svBit f_bit(svBit a, svBit b) { return a ^ b; }
double f_real(double a) { return a * 3.0; }
float f_sreal(float a) { return a + 0.5f; }
int f_unsigned(unsigned a) { return (int)(a >> 4); }
