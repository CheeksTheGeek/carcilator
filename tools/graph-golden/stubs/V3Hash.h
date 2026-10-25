// Stub of V3Hash.h: only used by V3Graph::hashGraphDebug, which is disabled.
#pragma once
#include <cstdint>
class V3Hash {
public:
    V3Hash& operator+=(uint32_t) { return *this; }
    uint32_t value() const { return 0; }
};
