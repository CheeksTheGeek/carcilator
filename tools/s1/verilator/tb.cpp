// trivial testbench: toggles CLK for CYCLES cycles, holds RST low (active-low) for a few cycles
#define STR2(x) #x
#define STR(x) STR2(x)
#include STR(VTOP_H)
#include STR(ROOT_H)
#include "verilated.h"
#include <cstdio>
#include <cstdlib>
int main(int argc, char** argv) {
  Verilated::commandArgs(argc, argv);
  VTOP* t = new VTOP;
  long cycles = argc > 1 ? atol(argv[1]) : 1000;
  t->CLKP = 0; 
#ifdef RSTP
  t->RSTP = RST_ACTIVE;
#endif
  t->eval();
  for (long i = 0; i < cycles; i++) {
#ifdef RSTP
    if (i == 4) t->RSTP = !RST_ACTIVE;
#endif
    t->CLKP = 1; t->eval();
    t->CLKP = 0; t->eval();
  }
  t->final();
  delete t;
  printf("root_bytes %zu model_bytes %zu\n", sizeof(ROOT_T), sizeof(VTOP));
  printf("done %ld cycles\n", cycles);
  return 0;
}
