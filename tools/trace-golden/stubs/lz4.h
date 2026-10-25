// Minimal declarations of the two liblz4 entry points fstcpp uses; this host has
// liblz4.so.1 but no lz4.h.  Linked against /usr/lib/x86_64-linux-gnu/liblz4.so.1.
#pragma once
#ifdef __cplusplus
extern "C" {
#endif
int LZ4_compressBound(int inputSize);
int LZ4_compress_default(const char* src, char* dst, int srcSize, int dstCapacity);
#ifdef __cplusplus
}
#endif
