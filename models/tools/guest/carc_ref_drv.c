// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Guest test driver for the pcie4_ref_ep register map (rtl/pcie4_ref_ep/README.md) served over vfio-user (PLAN.md D8).
// Probe runs the whole test: PIO over BAR0 RAM, then DMA runs of several lengths and source offsets, each completing via an
// interrupt: MSI (default), MSI-X (msix=1: four vectors, each run raises another) or legacy INTx (intx=1). Optional parts:
// flr=1 runs the whole test a second time after a function-level reset of the device (pci_reset_function: Device Control
// bit 15) and checks that the reset cleared the registers; big_kib=N adds DMAs of 32 KiB until N KiB were moved. With msix=1 a
// vector masked by the guest (disable_irq) keeps its message pending (in QEMU) until it is unmasked; with
// intx=1 the Command register's Interrupt Disable bit keeps the asserted line from interrupting until it is cleared. Prints
// exactly one result line:
//   GUEST: PASS (carc_ref_drv: <n> checks, <m> MSIs)
//   GUEST: FAIL (<reason>)
#include <linux/completion.h>
#include <linux/dma-mapping.h>
#include <linux/interrupt.h>
#include <linux/irq.h>
#include <linux/io.h>
#include <linux/module.h>
#include <linux/pci.h>
#include <linux/delay.h>
#include <linux/slab.h>

MODULE_LICENSE("GPL");
MODULE_AUTHOR("Copyright (c) 2026 Chaitanya Sharma. All rights reserved.");
MODULE_DESCRIPTION("pcie4_ref_ep guest test driver");

static unsigned int vendor = 0x1234;
static unsigned int device = 0x5678;
module_param(vendor, uint, 0444);
module_param(device, uint, 0444);
/* Seconds each DMA (and the LEN=0 error run) may take to raise its interrupt; raise it for a simulated RTL endpoint. */
static unsigned int dma_timeout_s = 5;
module_param(dma_timeout_s, uint, 0444);
/* Interrupt type: msix=1 uses MSI-X (up to MSIX_VECS vectors), intx=1 the legacy INTA line; neither: MSI. */
static unsigned int msix;
static unsigned int intx;
module_param(msix, uint, 0444);
module_param(intx, uint, 0444);
/* flr=1: after the first full pass, reset the function (FLR) and pass again. */
static unsigned int flr;
module_param(flr, uint, 0444);
/* ext=1: read the extended configuration space (0x100..0xFFF): the Device Serial Number capability the shell seeds. */
static unsigned int ext;
module_param(ext, uint, 0444);
/* big_kib=N: also move N KiB in 32 KiB DMAs (each read from and written back to guest memory). */
static unsigned int big_kib;
module_param(big_kib, uint, 0444);

#define REG_SRC_LO 0xF000
#define REG_SRC_HI 0xF004
#define REG_LEN    0xF008
#define REG_DST    0xF00C
#define REG_CTRL   0xF010
#define REG_STATUS 0xF014
#define REG_IRQCTL 0xF018 /* bit0 MSI-X, bit1 INTx, [15:8] MSI-X vector; reset: MSI */
#define REG_IRQST  0xF01C /* bit0 interrupt pending, W1C (drives the INTx line) */
#define ST_DONE  1
#define ST_ERROR 2
#define ST_BUSY  4
#define BAR_SIZE 0x10000
#define MSIX_VECS 4

struct drv {
	struct pci_dev *pdev;
	void __iomem *bar;
	struct completion done;
	atomic_t msis;
	atomic_t vec_hits[MSIX_VECS];
	int nvec;
	int cur_vec;
	int checks;
};

static int probed;
static char reason[160];

static irqreturn_t ref_isr(int irq, void *data)
{
	struct drv *d = data;

	if (intx) {
		/* shared legacy line: is it ours? acknowledge (this also deasserts the line) */
		if (!(ioread32(d->bar + REG_IRQST) & 1))
			return IRQ_NONE;
		iowrite32(1, d->bar + REG_IRQST);
	}
	atomic_inc(&d->msis);
	complete(&d->done);
	return IRQ_HANDLED;
}

static irqreturn_t ref_isr_vec(int irq, void *data)
{
	struct drv *d = data;
	int v;

	for (v = 0; v < d->nvec; v++)
		if (pci_irq_vector(d->pdev, v) == irq)
			atomic_inc(&d->vec_hits[v]);
	return ref_isr(irq, data);
}

#define FAIL(...) do { snprintf(reason, sizeof(reason), __VA_ARGS__); return -EIO; } while (0)

/* One 64-byte DMA run raising `ctl` (IRQ_CTRL), not waiting for the interrupt: the caller polls STATUS for DONE. */
static int dma_start(struct drv *d, u32 ctl, u8 **buf, dma_addr_t *bus)
{
	struct device *dev = &d->pdev->dev;
	u32 i;

	*buf = dma_alloc_coherent(dev, 128, bus, GFP_KERNEL);
	if (!*buf)
		FAIL("dma_alloc_coherent(128)");
	memset(*buf, 0, 128);
	for (i = 0; i < 64; i++)
		(*buf)[i] = (u8)(i * 3 + 7);
	iowrite32(ST_DONE | ST_ERROR, d->bar + REG_STATUS);
	iowrite32(ctl, d->bar + REG_IRQCTL);
	iowrite32(lower_32_bits(*bus), d->bar + REG_SRC_LO);
	iowrite32(upper_32_bits(*bus), d->bar + REG_SRC_HI);
	iowrite32(64, d->bar + REG_LEN);
	iowrite32(0x100, d->bar + REG_DST);
	reinit_completion(&d->done);
	iowrite32(1, d->bar + REG_CTRL);
	return 0;
}

static int dma_wait_done(struct drv *d)
{
	int tries;

	for (tries = 0; tries < dma_timeout_s * 100; tries++) {
		u32 st = ioread32(d->bar + REG_STATUS);

		if (st & ST_ERROR)
			FAIL("DMA status %#x", st);
		if (st & ST_DONE)
			return 0;
		msleep(10);
	}
	FAIL("DMA never completed (status %#x)", ioread32(d->bar + REG_STATUS));
}

/*
 * MSI-X masked vector: mask vector 0 in the guest (the table the guest writes is QEMU's emulation), run a DMA that raises it:
 * the endpoint's message reaches QEMU, finds the vector masked and stays pending there; no interrupt may arrive while it is
 * masked, and unmasking delivers it. The pending bit the guest reads at the PBA offset is NOT QEMU's here (QEMU leaves its PBA
 * region disabled for this device: the read goes to the endpoint), so it is the endpoint's own PBA, which stays 0: the
 * endpoint's table is programmed by the simulation's root complex, not by the guest, so for the endpoint the vector is not
 * masked. The endpoint's own pending bits, mask handling and delivery on unmask are checked by the msix_pba host program and
 * the testbench of rtl/pcie4_ref_ep, where the table is written through BAR0.
 */
static int pba_test(struct drv *d)
{
	int pos = pci_find_capability(d->pdev, PCI_CAP_ID_MSIX), irq0 = pci_irq_vector(d->pdev, 0);
	u32 pw, pb, tw, ctl;
	dma_addr_t bus;
	u8 *buf = NULL;
	int ret, tries;

	if (!pos)
		FAIL("no MSI-X capability");
	pci_read_config_dword(d->pdev, pos + PCI_MSIX_PBA, &pw);
	if ((pw & PCI_MSIX_PBA_BIR) != 0)
		FAIL("PBA is in BAR%u, want BAR0", pw & PCI_MSIX_PBA_BIR);
	pw &= ~PCI_MSIX_PBA_BIR;
	pb = ioread32(d->bar + pw);
	if (pb)
		FAIL("PBA = %#x before the test, want 0", pb);
	/* (a plain disable_irq() is lazy: the mask bit of the table is only written when the vector fires; UNLAZY masks it now) */
	irq_set_status_flags(irq0, IRQ_DISABLE_UNLAZY);
	disable_irq(irq0);
	pci_read_config_dword(d->pdev, pos + PCI_MSIX_TABLE, &tw);
	ctl = ioread32(d->bar + (tw & ~PCI_MSIX_TABLE_BIR) + 12);
	if (!(ctl & 1)) {
		snprintf(reason, sizeof(reason), "MSI-X table control of vector 0 = %#x after the mask, want bit 0 set", ctl);
		ret = -EIO;
		goto out;
	}
	ret = dma_start(d, 1 | 0 << 8, &buf, &bus);
	if (ret)
		goto out;
	ret = dma_wait_done(d);
	if (ret)
		goto out;
	/* the message goes through the simulation's link: give it time, then no interrupt may have arrived */
	for (tries = 0; tries < 40; tries++) {
		msleep(50);
		if (completion_done(&d->done)) {
			snprintf(reason, sizeof(reason), "MSI-X vector 0 interrupted while masked");
			ret = -EIO;
			goto out;
		}
	}
	d->checks++;
	enable_irq(irq0);
	if (!wait_for_completion_timeout(&d->done, dma_timeout_s * HZ)) {
		snprintf(reason, sizeof(reason), "no MSI-X interrupt after the unmask (PBA %#x)", ioread32(d->bar + pw));
		ret = -EIO;
		goto out_unmasked;
	}
	d->checks++;
	goto out_unmasked;
out:
	enable_irq(irq0);
out_unmasked:
	irq_clear_status_flags(irq0, IRQ_DISABLE_UNLAZY);
	iowrite32(ST_DONE | ST_ERROR, d->bar + REG_STATUS);
	if (buf)
		dma_free_coherent(&d->pdev->dev, 128, buf, bus);
	return ret;
}

/*
 * INTx Disable: with the Command register's Interrupt Disable bit set the asserted INTA line must not interrupt; clearing the bit
 * delivers it (the endpoint keeps the line asserted until IRQ_STATUS is acknowledged).
 */
static int intx_dis_test(struct drv *d)
{
	u16 cmd;
	dma_addr_t bus;
	u8 *buf = NULL;
	int ret;

	pci_read_config_word(d->pdev, PCI_COMMAND, &cmd);
	pci_write_config_word(d->pdev, PCI_COMMAND, cmd | PCI_COMMAND_INTX_DISABLE);
	ret = dma_start(d, 2, &buf, &bus);
	if (ret)
		goto out;
	ret = dma_wait_done(d);
	if (ret)
		goto out;
	msleep(500);
	if (completion_done(&d->done)) {
		snprintf(reason, sizeof(reason), "INTx interrupted with Interrupt Disable set");
		ret = -EIO;
		goto out;
	}
	if (!(ioread32(d->bar + REG_IRQST) & 1)) {
		snprintf(reason, sizeof(reason), "IRQ_STATUS clear: the endpoint did not raise INTA");
		ret = -EIO;
		goto out;
	}
	d->checks++;
	pci_write_config_word(d->pdev, PCI_COMMAND, cmd & ~PCI_COMMAND_INTX_DISABLE);
	if (!wait_for_completion_timeout(&d->done, dma_timeout_s * HZ)) {
		snprintf(reason, sizeof(reason), "no INTx interrupt after Interrupt Disable was cleared");
		ret = -EIO;
		goto out;
	}
	d->checks++;
	goto out_free;
out:
	pci_write_config_word(d->pdev, PCI_COMMAND, cmd & ~PCI_COMMAND_INTX_DISABLE);
out_free:
	iowrite32(ST_DONE | ST_ERROR, d->bar + REG_STATUS);
	if (buf)
		dma_free_coherent(&d->pdev->dev, 128, buf, bus);
	return ret;
}

static u32 pio_pat(u32 o)
{
	return o * 2654435761u ^ 0xA5A5u;
}

static int pio_check(struct drv *d)
{
	static const struct { u32 lo, hi; } ranges[] = { { 0, 0x2000 }, { 0xF040, 0xF800 } };
	int r;
	u32 o;

	for (r = 0; r < ARRAY_SIZE(ranges); r++) {
		for (o = ranges[r].lo; o < ranges[r].hi; o += 4)
			iowrite32(pio_pat(o), d->bar + o);
		for (o = ranges[r].lo; o < ranges[r].hi; o += 4) {
			u32 v = ioread32(d->bar + o);

			if (v != pio_pat(o))
				FAIL("PIO mismatch at %#x: %#x", o, v);
		}
		d->checks++;
	}
	/* Narrow accesses. */
	iowrite32(0, d->bar + 0x100);
	iowrite8(0x5a, d->bar + 0x100);
	iowrite16(0xbeef, d->bar + 0x102);
	if (ioread32(d->bar + 0x100) != 0xbeef005a)
		FAIL("byte/word PIO merge: %#x", ioread32(d->bar + 0x100));
	d->checks++;
	return 0;
}

/* Select what the next completion raises: the vector of run `run` for MSI-X, INTx, or MSI. */
static void irq_select(struct drv *d, int run)
{
	u32 ctl = 0;

	if (msix) {
		d->cur_vec = run % d->nvec;
		ctl = 1 | d->cur_vec << 8;
	} else if (intx) {
		ctl = 2;
	}
	iowrite32(ctl, d->bar + REG_IRQCTL);
}

/* quick: a long run (no per-dword BAR traffic; the guest-memory write-back is checked in full, BAR0 at a few places). */
static int dma_run(struct drv *d, u32 len, u32 off, u32 dst, int run, bool quick)
{
	struct device *dev = &d->pdev->dev;
	size_t sz = 2 * (size_t)len + off;
	dma_addr_t bus;
	u8 *buf = dma_alloc_coherent(dev, sz, &bus, GFP_KERNEL);
	u32 i, st;
	int msis0 = atomic_read(&d->msis), ret = 0;
	int hits0 = msix ? atomic_read(&d->vec_hits[run % d->nvec]) : 0;

	if (!buf)
		FAIL("dma_alloc_coherent(%zu)", sz);
	memset(buf, 0, sz);
	for (i = 0; i < len; i++)
		buf[off + i] = (u8)(i * 7 + run * 13 + 1);
	if (!quick)
		memset_io(d->bar + dst, 0xA5, len);

	irq_select(d, run);
	iowrite32(lower_32_bits(bus + off), d->bar + REG_SRC_LO);
	iowrite32(upper_32_bits(bus + off), d->bar + REG_SRC_HI);
	iowrite32(len, d->bar + REG_LEN);
	iowrite32(dst, d->bar + REG_DST);
	reinit_completion(&d->done);
	iowrite32(1, d->bar + REG_CTRL);
	if (!wait_for_completion_timeout(&d->done, dma_timeout_s * HZ)) {
		snprintf(reason, sizeof(reason), "len=%u off=%u: no interrupt in %u s (status %#x)", len, off, dma_timeout_s,
			 ioread32(d->bar + REG_STATUS));
		ret = -EIO;
		goto out;
	}
	st = ioread32(d->bar + REG_STATUS);
	if (!(st & ST_DONE) || (st & ST_ERROR)) {
		snprintf(reason, sizeof(reason), "len=%u off=%u: status %#x", len, off, st);
		ret = -EIO;
		goto out;
	}
	d->checks++;
	iowrite32(ST_DONE | ST_ERROR, d->bar + REG_STATUS); /* W1C */
	if (ioread32(d->bar + REG_STATUS) & (ST_DONE | ST_ERROR)) {
		snprintf(reason, sizeof(reason), "len=%u: STATUS W1C failed", len);
		ret = -EIO;
		goto out;
	}
	for (i = 0; i < len; i += quick ? len / 4 - 4 : 4) {
		u32 want = le32_to_cpup((__le32 *)(buf + off + i)), got = ioread32(d->bar + dst + i);

		if (got != want) {
			snprintf(reason, sizeof(reason), "len=%u off=%u: BAR0 RAM @%#x = %#x, want %#x", len, off,
				 dst + i, got, want);
			ret = -EIO;
			goto out;
		}
	}
	d->checks++;
	for (i = 0; i < len; i++) {
		if (buf[off + len + i] != (u8)(i * 7 + run * 13 + 1)) {
			snprintf(reason, sizeof(reason), "len=%u off=%u: write-back byte %u = %#x", len, off, i,
				 buf[off + len + i]);
			ret = -EIO;
			goto out;
		}
	}
	d->checks++;
	if (atomic_read(&d->msis) != msis0 + 1) {
		snprintf(reason, sizeof(reason), "len=%u: %d interrupts for one run", len, atomic_read(&d->msis) - msis0);
		ret = -EIO;
	} else if (msix && atomic_read(&d->vec_hits[run % d->nvec]) != hits0 + 1) {
		snprintf(reason, sizeof(reason), "len=%u: MSI-X vector %d did not fire for run %d", len, run % d->nvec, run);
		ret = -EIO;
	}
out:
	dma_free_coherent(dev, sz, buf, bus);
	return ret;
}

static int run_tests(struct drv *d, int *run)
{
	static const u32 lens[] = { 4, 64, 100, 4096, 16384 };
	static const u32 offs[] = { 0, 4, 36 };
	int i, j, ret;
	u32 st;

	ret = pio_check(d);
	if (ret)
		return ret;
	/* Error path: LEN=0 must set ERROR and still raise an interrupt. */
	irq_select(d, (*run)++);
	reinit_completion(&d->done);
	iowrite32(0, d->bar + REG_LEN);
	iowrite32(0, d->bar + REG_DST);
	iowrite32(1, d->bar + REG_CTRL);
	if (!wait_for_completion_timeout(&d->done, dma_timeout_s * HZ))
		FAIL("LEN=0: no interrupt");
	st = ioread32(d->bar + REG_STATUS);
	if (!(st & ST_ERROR))
		FAIL("LEN=0: ERROR not set (status %#x)", st);
	iowrite32(ST_DONE | ST_ERROR, d->bar + REG_STATUS);
	d->checks++;

	for (i = 0; i < ARRAY_SIZE(lens); i++)
		for (j = 0; j < ARRAY_SIZE(offs); j++) {
			ret = dma_run(d, lens[i], offs[j], 0x100 + 0x40 * j, (*run)++, false);
			if (ret)
				return ret;
		}
	return 0;
}

#define RUN_MSIS (1 + 5 * 3)

/* The shell seeds a Device Serial Number capability at 0x100 (cfg_dsn = 0x0123456789ABCDEF, driven by the application). */
static int ext_cfg_test(struct drv *d)
{
	u32 hdr, lo, hi, z, o;
	int pos;

	if (d->pdev->cfg_size < 4096)
		FAIL("config space is %d bytes, want 4096", d->pdev->cfg_size);
	pci_read_config_dword(d->pdev, 0x100, &hdr);
	pci_read_config_dword(d->pdev, 0x104, &lo);
	pci_read_config_dword(d->pdev, 0x108, &hi);
	if (hdr != 0x00010003 || lo != 0x89ABCDEF || hi != 0x01234567)
		FAIL("ext config 0x100: %#x %#x %#x, want 0x10003 0x89abcdef 0x1234567", hdr, lo, hi);
	pos = pci_find_ext_capability(d->pdev, PCI_EXT_CAP_ID_DSN);
	if (pos != 0x100)
		FAIL("pci_find_ext_capability(DSN) = %#x, want 0x100", pos);
	if (pci_get_dsn(d->pdev) != 0x0123456789ABCDEFull)
		FAIL("pci_get_dsn = %#llx", (unsigned long long)pci_get_dsn(d->pdev));
	/* the rest of the extended space reads 0 (and is read-only) */
	for (o = 0x10c; o < 0x1000; o += 4) {
		pci_write_config_dword(d->pdev, o, 0xffffffff);
		pci_read_config_dword(d->pdev, o, &z);
		if (z)
			FAIL("ext config %#x = %#x, want 0", o, z);
	}
	d->checks++;
	return 0;
}

/* The function-level reset: what the endpoint's registers hold must be gone afterwards, BAR0 RAM (memory) is kept. */
static int flr_test(struct drv *d)
{
	int ret;

	iowrite32(0x12345678, d->bar + REG_SRC_LO);
	iowrite32(0x600, d->bar + 0x3F0);
	if (ioread32(d->bar + REG_SRC_LO) != 0x12345678)
		FAIL("FLR: SRC_LO write did not stick");
	ret = pci_reset_function_locked(d->pdev);
	if (ret)
		FAIL("pci_reset_function_locked %d", ret);
	if (ioread32(d->bar + REG_SRC_LO) != 0)
		FAIL("FLR: SRC_LO = %#x after the reset, want 0", ioread32(d->bar + REG_SRC_LO));
	if (ioread32(d->bar + REG_IRQCTL) != 0)
		FAIL("FLR: IRQ_CTRL = %#x after the reset, want 0", ioread32(d->bar + REG_IRQCTL));
	if (ioread32(d->bar + 0x3F0) != 0x600)
		FAIL("FLR: BAR0 RAM = %#x after the reset, want 0x600", ioread32(d->bar + 0x3F0));
	d->checks++;
	return 0;
}

static int ref_probe(struct pci_dev *pdev, const struct pci_device_id *id)
{
	struct drv *d;
	int ret, nv, i, run = 0, want = RUN_MSIS, extra = 0;
	unsigned int flags = intx ? PCI_IRQ_INTX : msix ? PCI_IRQ_MSIX : PCI_IRQ_MSI;
	unsigned int sx = 0;

	probed = 1;
	d = devm_kzalloc(&pdev->dev, sizeof(*d), GFP_KERNEL);
	if (!d)
		return -ENOMEM;
	d->pdev = pdev;
	init_completion(&d->done);
	atomic_set(&d->msis, 0);
	pci_set_drvdata(pdev, d);

	ret = pci_enable_device(pdev);
	if (ret) {
		snprintf(reason, sizeof(reason), "pci_enable_device %d", ret);
		goto fail;
	}
	pci_set_master(pdev);
	ret = dma_set_mask_and_coherent(&pdev->dev, DMA_BIT_MASK(64));
	if (ret) {
		snprintf(reason, sizeof(reason), "dma_set_mask %d", ret);
		goto fail_dis;
	}
	ret = pci_request_regions(pdev, "carc_ref_drv");
	if (ret) {
		snprintf(reason, sizeof(reason), "pci_request_regions %d", ret);
		goto fail_dis;
	}
	d->bar = pci_iomap(pdev, 0, 0);
	if (!d->bar || pci_resource_len(pdev, 0) < BAR_SIZE) {
		snprintf(reason, sizeof(reason), "BAR0 map/size (%llu)", (unsigned long long)pci_resource_len(pdev, 0));
		ret = -EIO;
		goto fail_reg;
	}
	nv = pci_alloc_irq_vectors(pdev, 1, msix ? MSIX_VECS : 1, flags);
	if (nv < 1) {
		snprintf(reason, sizeof(reason), "pci_alloc_irq_vectors(%s) %d", intx ? "INTx" : msix ? "MSI-X" : "MSI", nv);
		ret = -EIO;
		goto fail_unmap;
	}
	d->nvec = nv;
	if (intx)
		sx = IRQF_SHARED;
	for (i = 0; i < nv; i++) {
		ret = request_irq(pci_irq_vector(pdev, i), msix ? ref_isr_vec : ref_isr, sx, "carc_ref_drv", d);
		if (ret) {
			snprintf(reason, sizeof(reason), "request_irq %d (vector %d)", ret, i);
			while (i--)
				free_irq(pci_irq_vector(pdev, i), d);
			goto fail_vec;
		}
	}
	printk(KERN_EMERG "GUEST: interrupts: %s, %d vector(s)%s%s\n", intx ? "INTx" : msix ? "MSI-X" : "MSI", nv,
	       flr ? ", FLR between passes" : "", big_kib ? ", long DMA" : "");
	ret = run_tests(d, &run);
	if (ret)
		goto fail_irq;
	if (msix) {
		ret = pba_test(d);
		if (ret)
			goto fail_irq;
		extra++;
	}
	if (intx) {
		ret = intx_dis_test(d);
		if (ret)
			goto fail_irq;
		extra++;
	}
	if (flr) {
		ret = flr_test(d);
		if (ret)
			goto fail_irq;
		ret = run_tests(d, &run);
		if (ret)
			goto fail_irq;
		want *= 2;
	}
	if (ext) {
		ret = ext_cfg_test(d);
		if (ret)
			goto fail_irq;
	}
	for (i = 0; i < big_kib / 32; i++) {
		ret = dma_run(d, 32768, 4 * (i & 1), 0x100, run++, true);
		if (ret)
			goto fail_irq;
		want++;
	}
	want += extra;
	if (atomic_read(&d->msis) != want) {
		snprintf(reason, sizeof(reason), "interrupt count %d, want %d", atomic_read(&d->msis), want);
		ret = -EIO;
		goto fail_irq;
	}
	printk(KERN_EMERG "GUEST: PASS (carc_ref_drv: %d checks, %d MSIs)\n", d->checks, atomic_read(&d->msis));
	return 0;
fail_irq:
	for (i = 0; i < nv; i++)
		free_irq(pci_irq_vector(pdev, i), d);
fail_vec:
	pci_free_irq_vectors(pdev);
fail_unmap:
	pci_iounmap(pdev, d->bar);
fail_reg:
	pci_release_regions(pdev);
fail_dis:
	pci_disable_device(pdev);
fail:
	printk(KERN_EMERG "GUEST: FAIL (%s)\n", reason[0] ? reason : "probe error");
	return ret ? ret : -EIO;
}

static struct pci_device_id ids[2];
static struct pci_driver ref_driver = {
	.name = "carc_ref_drv",
	.id_table = ids,
	.probe = ref_probe,
};

static int __init ref_init(void)
{
	int ret;

	ids[0] = (struct pci_device_id){ PCI_DEVICE(vendor, device) };
	ret = pci_register_driver(&ref_driver);
	if (ret) {
		printk(KERN_EMERG "GUEST: FAIL (pci_register_driver %d)\n", ret);
		return ret;
	}
	if (!probed) {
		printk(KERN_EMERG "GUEST: FAIL (device %04x:%04x not found)\n", vendor, device);
		pci_unregister_driver(&ref_driver);
		return -ENODEV;
	}
	return 0;
}

static void __exit ref_exit(void)
{
	pci_unregister_driver(&ref_driver);
}

module_init(ref_init);
module_exit(ref_exit);
