#include "svdpi.h"
int popc(const svBitVecVal* v) {
  int n = 0;
  for (int i = 0; i < 100; i++) n += (v[i / 32] >> (i % 32)) & 1;
  return n;
}
void rot(const svBitVecVal* v, svBitVecVal* o) {
  /* rotate left by one in 70 bits */
  unsigned top = (v[2] >> 5) & 1;
  unsigned c0 = v[0] >> 31, c1 = v[1] >> 31;
  o[0] = (v[0] << 1) | top;
  o[1] = (v[1] << 1) | c0;
  o[2] = ((v[2] << 1) | c1) & 0x3f;
}
void bump(svBitVecVal* v) {
  for (int i = 0; i < 5; i++) {
    unsigned old = v[i];
    v[i] = old + 1;
    if (v[i] >= old) break;
  }
  v[4] &= 3;
}
