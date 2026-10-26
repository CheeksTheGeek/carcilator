#include "svdpi.h"
svLogic inv(svLogic a) { return a == sv_0 ? sv_1 : a == sv_1 ? sv_0 : sv_x; }
void flip(const svLogicVecVal* a, svLogicVecVal* o) {
  o->aval = ~a->aval & 0xff;
  o->bval = a->bval;
}
