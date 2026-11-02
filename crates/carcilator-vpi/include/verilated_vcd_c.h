// Stand-in for Verilator's verilated_vcd_c.h: tracing from a C++ main is not provided
// (VM_TRACE is 0), the class only lets a `#if VM_TRACE` free file compile.
#ifndef CARCILATOR_VERILATED_VCD_C_H
#define CARCILATOR_VERILATED_VCD_C_H
#include "verilated.h"
class VerilatedVcdC {
public:
    void open(const char*) {}
    void dump(uint64_t) {}
    void flush() {}
    void close() {}
    void set_time_unit(const char*) {}
    void set_time_resolution(const char*) {}
};
#endif
