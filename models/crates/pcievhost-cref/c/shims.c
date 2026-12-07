// Stubs for the VProc/PLI symbols the leaf C modules reference, and exported wrappers of header-only (static inline)
// functions that differential tests need. Agents append wrappers here under a comment naming their module.
#include <stdint.h>
#include <stdlib.h>
#include <stdio.h>
int VWrite(unsigned addr, unsigned data, int delta, unsigned node) { (void)delta; (void)node; fprintf(stderr, "cref: VWrite(%x, %x)\n", addr, data); if (addr) abort(); return 0; }
int getArgs(void *a, void *b) { (void)a; (void)b; return 0; }
int updateArgs(void *a, void *b) { (void)a; (void)b; return 0; }
void *vpi_handle(int t, void *r) { (void)t; (void)r; return 0; }

// A2: exported wrappers of the header-only (static inline) flit_dlp.h and tlp_prefix.h functions
#include "flit_dlp.h"
#include "tlp_prefix.h"
void a2_FlitDlpEncode(const FlitDlp_t *d, uint8_t dlp[6]) { FlitDlpEncode(d, dlp); }
void a2_FlitDlpDecode(const uint8_t dlp[6], FlitDlp_t *d) { FlitDlpDecode(dlp, d); }
void a2_FlitDlpIdle(uint8_t dlp[6]) { FlitDlpIdle(dlp); }
void a2_FlitDlpNop(unsigned next_tx_seq, uint8_t dlp[6]) { FlitDlpNop(next_tx_seq, dlp); }
void a2_FlitDlpPayload(unsigned seq, uint8_t dlp[6]) { FlitDlpPayload(seq, dlp); }
void a2_FlitDlpAckNak(int replay_cmd, unsigned last_seq, uint8_t dlp[6]) { FlitDlpAckNak(replay_cmd, last_seq, dlp); }
unsigned a2_FlitOptFcEncode(const FlitOptFc_t *f) { return FlitOptFcEncode(f); }
int a2_FlitOptFcDecode(unsigned payload, FlitOptFc_t *out) { return FlitOptFcDecode(payload, out); }
unsigned a2_FlitMarkerEncode(const FlitMarker_t *m) { return FlitMarkerEncode(m); }
int a2_FlitMarkerDecode(unsigned payload, FlitMarker_t *out) { return FlitMarkerDecode(payload, out); }
int a2_TlpPrefixSkip(uint16_t *hdr, int maxelems, int *npfx) { return TlpPrefixSkip(hdr, maxelems, npfx); }
// A3: gen6_nego, mod_ts, ts_retimer, skp_sched, ltssm_rate (header-only static inline -> exported wrappers)
#include "pci_express.h"
#include "ltssm_rate.h"
#include "mod_ts.h"
#include "ts_retimer.h"
#include "skp_sched.h"

// pci_express.h (used by ltssm_rate.h / gen6_nego.c)
int cref_GenToTsRate(int gen) { return GenToTsRate((PcieGen_t)gen); }
int cref_TsRateToGen(int rate) { return (int)TsRateToGen(rate); }
int cref_IsGen6Plus(int g) { return IS_GEN6_PLUS(g) ? 1 : 0; }

// ltssm_rate.h
int cref_TsRateSymbol(int gen, int change_speed, int change_auto) { return TsRateSymbol(gen, change_speed, change_auto); }
int cref_NegotiateRate(int local_rate, int remote_rate) { return NegotiateRate(local_rate, remote_rate); }
void cref_TsEqPack(const TsEqPayload_t *eq, uint8_t *sym) { TsEqPack(eq, sym); }
void cref_TsEqUnpack(const uint8_t *sym, TsEqPayload_t *eq) { TsEqUnpack(sym, eq); }
int cref_TsEqSymbolValue(const TsEqPayload_t *eq, int sym_index) { return TsEqSymbolValue(eq, sym_index); }

// mod_ts.h
unsigned cref_ModTsInfo1FromAltProto(unsigned status, unsigned details) { return ModTsInfo1FromAltProto(status, details); }
unsigned cref_ModTsApStatus(unsigned info1) { return ModTsApStatus(info1); }
unsigned cref_ModTsApDetails(unsigned info1) { return ModTsApDetails(info1); }
int cref_ModTsParity(const int *sym) { return ModTsParity(sym); }
void cref_ModTsEncode(const ModTs_t *ts, int *sym) { ModTsEncode(ts, sym); }
int cref_ModTsDecode(const int *sym, ModTs_t *ts) { return ModTsDecode(sym, ts); }
int cref_ModTsConsecutive(const int *prev, const int *curr) { return ModTsConsecutive(prev, curr); }
int cref_ModTsSymbols8To14Identical(const int *a, const int *b) { return ModTsSymbols8To14Identical(a, b); }
int cref_TsElbcEncode(int base_control, unsigned elbc) { return TsElbcEncode(base_control, elbc); }
unsigned cref_TsElbcField(int control) { return TsElbcField(control); }
int cref_TsElbcModifiedTsSupported(int control) { return TsElbcModifiedTsSupported(control); }
void cref_ModTsApInit(ModTsApCtx_t *ctx, int is_downstream, int supports, unsigned vendor_id, unsigned details) { ModTsApInit(ctx, is_downstream, supports, vendor_id, details); }
unsigned cref_ModTsApRespondUsage(const ModTsApCtx_t *ctx, unsigned rx_usage) { return ModTsApRespondUsage(ctx, rx_usage); }
void cref_ModTsApObserveTs1(ModTsApCtx_t *ctx, const ModTs_t *ts) { ModTsApObserveTs1(ctx, ts); }
void cref_ModTsApBuildTs1(const ModTsApCtx_t *ctx, ModTs_t *ts) { ModTsApBuildTs1(ctx, ts); }
int cref_ModTsApMayConfirm(const ModTsApCtx_t *ctx) { return ModTsApMayConfirm(ctx); }
int cref_ModTsApBuildTs2(ModTsApCtx_t *ctx, ModTs_t *ts) { return ModTsApBuildTs2(ctx, ts); }
void cref_ModTsApObserveTs2(ModTsApCtx_t *ctx, const ModTs_t *ts) { ModTsApObserveTs2(ctx, ts); }
int cref_ModTsApResolve(ModTsApCtx_t *ctx) { return (int)ModTsApResolve(ctx); }

// ts_retimer.h
int cref_TsRetimerEncodeControl(int base, int rp, int two, int r2p5) { return TsRetimerEncodeControl(base, rp, two, r2p5); }
int cref_TsRetimerIsRate2p5(int rate_sym) { return TsRetimerIsRate2p5(rate_sym); }
int cref_TsRetimerPresentFromControl(int control, int r2p5) { return TsRetimerPresentFromControl(control, r2p5); }
int cref_TsTwoRetimersFromControl(int control, int r2p5) { return TsTwoRetimersFromControl(control, r2p5); }
void cref_TsRetimerLatchReset(TsRetimerLatch_t *l) { TsRetimerLatchReset(l); }
void cref_TsRetimerLatchObserveTs2(TsRetimerLatch_t *l, int lane, int control, int r2p5) { TsRetimerLatchObserveTs2(l, lane, control, r2p5); }
uint16_t cref_TsRetimerLinkStatus2(const TsRetimerLatch_t *l, uint32_t caps2, int lanes) { return TsRetimerLinkStatus2(l, caps2, lanes); }

// skp_sched.h
int cref_SkpEncodingForRate(int rate) { return (int)SkpEncodingForRate(rate); }
int cref_SkpOsAlternates(int rate, int flit) { return SkpOsAlternates(rate, flit); }
int cref_SkpOsKind(int rate, int flit, int index) { return (int)SkpOsKind(rate, flit, index); }
int cref_SkpSchedIntervalSymbols(int rate, int sris) { return SkpSchedIntervalSymbols(rate, sris); }
int cref_SkpSchedIntervalLegal(int rate, int sris, int interval) { return SkpSchedIntervalLegal(rate, sris, interval); }
int cref_SkpFlitIntervalFlits(int mode, int width) { return SkpFlitIntervalFlits((SkpClockMode_e)mode, width); }
int cref_SkpClockModeFor(int rate, int sris) { return (int)SkpClockModeFor(rate, sris); }
