// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Guest-side BAR test for the vfio-user bridge (PLAN.md D8): runs as PID 1's child in a minimal Linux guest, finds the PCI
// device <vendor>:<device>, enables memory decoding, maps BAR<n> through sysfs resource<n> and checks every access width
// (8/16/32/64-bit) and a pattern over the BAR's first <len> bytes. Prints exactly one result line on stdout:
//   GUEST: PASS (bar_test <vvvv>:<dddd> bar<n> <len> bytes, <checks> checks)
//   GUEST: FAIL (<reason>)
// Usage: bar_test <vendor hex> <device hex> [bar] [len]
#include <dirent.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

static unsigned long rd_hex(const char *path) {
    FILE *f = fopen(path, "r");
    unsigned long v = 0;
    if (f) {
        if (fscanf(f, "%lx", &v) != 1) v = 0;
        fclose(f);
    }
    return v;
}

static int fail(const char *why) {
    printf("GUEST: FAIL (%s)\n", why);
    fflush(stdout);
    return 1;
}

int main(int argc, char **argv) {
    if (argc < 3) return fail("usage: bar_test <vendor> <device> [bar] [len]");
    unsigned long ven = strtoul(argv[1], 0, 16), dev = strtoul(argv[2], 0, 16);
    int bar = argc > 3 ? atoi(argv[3]) : 0;
    size_t len = argc > 4 ? strtoul(argv[4], 0, 0) : 4096;

    char base[512] = "";
    DIR *d = opendir("/sys/bus/pci/devices");
    if (!d) return fail("no /sys/bus/pci/devices");
    struct dirent *e;
    while ((e = readdir(d))) {
        if (e->d_name[0] == '.') continue;
        char p[600];
        snprintf(p, sizeof p, "/sys/bus/pci/devices/%s/vendor", e->d_name);
        unsigned long v = rd_hex(p);
        snprintf(p, sizeof p, "/sys/bus/pci/devices/%s/device", e->d_name);
        if (v == ven && rd_hex(p) == dev) {
            snprintf(base, sizeof base, "/sys/bus/pci/devices/%s", e->d_name);
            break;
        }
    }
    closedir(d);
    if (!base[0]) return fail("device not found");

    // enable memory space + bus master in the command register (config offset 4)
    char p[600];
    snprintf(p, sizeof p, "%s/config", base);
    int cfd = open(p, O_RDWR);
    if (cfd < 0) return fail("open config");
    uint16_t cmd = 0;
    if (pread(cfd, &cmd, 2, 4) != 2) return fail("read command");
    cmd |= 0x6;
    if (pwrite(cfd, &cmd, 2, 4) != 2) return fail("write command");
    close(cfd);

    snprintf(p, sizeof p, "%s/resource%d", base, bar);
    int fd = open(p, O_RDWR | O_SYNC);
    if (fd < 0) return fail("open resource");
    volatile uint8_t *m = mmap(0, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (m == MAP_FAILED) return fail("mmap resource");

    unsigned long checks = 0, bad = 0;
    // every access width at a few offsets
    for (size_t off = 0; off + 8 <= len && off < 256; off += 8) {
        *(volatile uint64_t *)(m + off) = 0x0123456789abcdefull ^ off;
        checks++;
        if (*(volatile uint64_t *)(m + off) != (0x0123456789abcdefull ^ off)) bad++;
        *(volatile uint32_t *)(m + off) = 0xdeadbeefu ^ (uint32_t)off;
        checks++;
        if (*(volatile uint32_t *)(m + off) != (0xdeadbeefu ^ (uint32_t)off)) bad++;
        *(volatile uint16_t *)(m + off + 4) = (uint16_t)(0xa55a ^ off);
        checks++;
        if (*(volatile uint16_t *)(m + off + 4) != (uint16_t)(0xa55a ^ off)) bad++;
        *(volatile uint8_t *)(m + off + 7) = (uint8_t)(0x3c ^ off);
        checks++;
        if (*(volatile uint8_t *)(m + off + 7) != (uint8_t)(0x3c ^ off)) bad++;
    }
    // a pattern over the whole window, written then read back
    uint32_t x = 0x9e3779b9u;
    for (size_t off = 0; off + 4 <= len; off += 4) {
        x ^= x << 13; x ^= x >> 17; x ^= x << 5;
        *(volatile uint32_t *)(m + off) = x;
    }
    x = 0x9e3779b9u;
    for (size_t off = 0; off + 4 <= len; off += 4) {
        x ^= x << 13; x ^= x >> 17; x ^= x << 5;
        checks++;
        if (*(volatile uint32_t *)(m + off) != x) bad++;
    }
    if (bad) {
        char why[128];
        snprintf(why, sizeof why, "%lu of %lu checks mismatched", bad, checks);
        return fail(why);
    }
    printf("GUEST: PASS (bar_test %04lx:%04lx bar%d %zu bytes, %lu checks)\n", ven, dev, bar, len, checks);
    fflush(stdout);
    return 0;
}
