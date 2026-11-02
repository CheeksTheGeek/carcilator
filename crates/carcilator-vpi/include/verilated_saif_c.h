// Stand-in for Verilator's verilated_saif_c.h (see verilated.h): the waveform file is written by the Rust
// tracer (`carcilator-trace`) through the `carc_shim_trace_*` entry points of the executable.
#ifndef CARCILATOR_VERILATED_SAIF_C_H
#define CARCILATOR_VERILATED_SAIF_C_H
#include "verilated.h"
extern "C" {
int carc_shim_trace_new(int kind);
void carc_shim_trace_attach(int id, int levels);
void carc_shim_trace_time_str(int id, int which, const char* s);
int carc_shim_trace_open(int id, const char* path);
void carc_shim_trace_dump(int id, uint64_t time);
void carc_shim_trace_flush(int id);
void carc_shim_trace_close(int id);
int carc_shim_trace_is_open(int id);
}
class VerilatedSaifC {
public:
    VerilatedSaifC() : m_id(carc_shim_trace_new(2)) {}
    ~VerilatedSaifC() { close(); }
    void open(const char* filename) { carc_shim_trace_open(m_id, filename); }
    bool isOpen() const { return carc_shim_trace_is_open(m_id) != 0; }
    template <typename T> void dump(T timeui) { carc_shim_trace_dump(m_id, (uint64_t)timeui); }
    void flush() { carc_shim_trace_flush(m_id); }
    void close() { if (isOpen()) carc_shim_trace_close(m_id); }
    void set_time_unit(const char* unit) { carc_shim_trace_time_str(m_id, 0, unit); }
    void set_time_unit(const std::string& unit) { set_time_unit(unit.c_str()); }
    void set_time_resolution(const char* unit) { carc_shim_trace_time_str(m_id, 1, unit); }
    void set_time_resolution(const std::string& unit) { set_time_resolution(unit.c_str()); }
    void rolloverSize(size_t) {}
    void spTrace(void*) {}
    void carcAttach(int levels) { carc_shim_trace_attach(m_id, levels); }
private:
    int m_id;
};
#endif
