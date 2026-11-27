// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Guest test driver for the pcie4_ref_ep register map (rtl/pcie4_ref_ep/README.md) served over vfio-user (PLAN.md D8).
// Probe runs the whole test: PIO over BAR0 RAM, then DMA runs of several lengths and source offsets, each completing via
// MSI. Prints exactly one result line:
//   GUEST: PASS (carc_ref_drv: <n> checks, <m> MSIs)
//   GUEST: FAIL (<reason>)
#include <linux/completion.h>
#include <linux/dma-mapping.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/module.h>
#include <linux/pci.h>
#include <linux/slab.h>

MODULE_LICENSE("GPL");
MODULE_AUTHOR("Copyright (c) 2026 Chaitanya Sharma. All rights reserved.");
MODULE_DESCRIPTION("pcie4_ref_ep guest test driver");

static unsigned int vendor = 0x1234;
static unsigned int device = 0x5678;
module_param(vendor, uint, 0444);
module_param(device, uint, 0444);
/* Seconds each DMA (and the LEN=0 error run) may take to raise its MSI; raise it for a simulated RTL endpoint. */
static unsigned int dma_timeout_s = 5;
module_param(dma_timeout_s, uint, 0444);

#define REG_SRC_LO 0xF000
#define REG_SRC_HI 0xF004
#define REG_LEN    0xF008
#define REG_DST    0xF00C
#define REG_CTRL   0xF010
#define REG_STATUS 0xF014
#define ST_DONE  1
#define ST_ERROR 2
#define ST_BUSY  4
#define BAR_SIZE 0x10000

struct drv {
	struct pci_dev *pdev;
	void __iomem *bar;
	struct completion done;
	atomic_t msis;
	int checks;
};

static int probed;
static char reason[160];

static irqreturn_t ref_isr(int irq, void *data)
{
	struct drv *d = data;

	atomic_inc(&d->msis);
	complete(&d->done);
	return IRQ_HANDLED;
}

#define FAIL(...) do { snprintf(reason, sizeof(reason), __VA_ARGS__); return -EIO; } while (0)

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

static int dma_run(struct drv *d, u32 len, u32 off, u32 dst, int run)
{
	struct device *dev = &d->pdev->dev;
	size_t sz = 2 * (size_t)len + off;
	dma_addr_t bus;
	u8 *buf = dma_alloc_coherent(dev, sz, &bus, GFP_KERNEL);
	u32 i, st;
	int msis0 = atomic_read(&d->msis), ret = 0;

	if (!buf)
		FAIL("dma_alloc_coherent(%zu)", sz);
	memset(buf, 0, sz);
	for (i = 0; i < len; i++)
		buf[off + i] = (u8)(i * 7 + run * 13 + 1);
	memset_io(d->bar + dst, 0xA5, len);

	iowrite32(lower_32_bits(bus + off), d->bar + REG_SRC_LO);
	iowrite32(upper_32_bits(bus + off), d->bar + REG_SRC_HI);
	iowrite32(len, d->bar + REG_LEN);
	iowrite32(dst, d->bar + REG_DST);
	reinit_completion(&d->done);
	iowrite32(1, d->bar + REG_CTRL);
	if (!wait_for_completion_timeout(&d->done, dma_timeout_s * HZ)) {
		snprintf(reason, sizeof(reason), "len=%u off=%u: no MSI in %u s (status %#x)", len, off, dma_timeout_s,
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
	for (i = 0; i < len; i += 4) {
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
		snprintf(reason, sizeof(reason), "len=%u: %d MSIs for one run", len, atomic_read(&d->msis) - msis0);
		ret = -EIO;
	}
out:
	dma_free_coherent(dev, sz, buf, bus);
	return ret;
}

static int run_tests(struct drv *d)
{
	static const u32 lens[] = { 4, 64, 100, 4096, 16384 };
	static const u32 offs[] = { 0, 4, 36 };
	int i, j, run = 0, ret;
	u32 st;

	ret = pio_check(d);
	if (ret)
		return ret;
	/* Error path: LEN=0 must set ERROR and still raise an MSI. */
	reinit_completion(&d->done);
	iowrite32(0, d->bar + REG_LEN);
	iowrite32(0, d->bar + REG_DST);
	iowrite32(1, d->bar + REG_CTRL);
	if (!wait_for_completion_timeout(&d->done, dma_timeout_s * HZ))
		FAIL("LEN=0: no MSI");
	st = ioread32(d->bar + REG_STATUS);
	if (!(st & ST_ERROR))
		FAIL("LEN=0: ERROR not set (status %#x)", st);
	iowrite32(ST_DONE | ST_ERROR, d->bar + REG_STATUS);
	d->checks++;

	for (i = 0; i < ARRAY_SIZE(lens); i++)
		for (j = 0; j < ARRAY_SIZE(offs); j++) {
			ret = dma_run(d, lens[i], offs[j], 0x100 + 0x40 * j, run++);
			if (ret)
				return ret;
		}
	return 0;
}

#define EXPECT_MSIS (1 + 5 * 3)

static int ref_probe(struct pci_dev *pdev, const struct pci_device_id *id)
{
	struct drv *d;
	int ret, nv;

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
	nv = pci_alloc_irq_vectors(pdev, 1, 1, PCI_IRQ_MSI);
	if (nv < 1) {
		snprintf(reason, sizeof(reason), "pci_alloc_irq_vectors(MSI) %d", nv);
		ret = -EIO;
		goto fail_unmap;
	}
	ret = request_irq(pci_irq_vector(pdev, 0), ref_isr, 0, "carc_ref_drv", d);
	if (ret) {
		snprintf(reason, sizeof(reason), "request_irq %d", ret);
		goto fail_vec;
	}
	ret = run_tests(d);
	if (ret)
		goto fail_irq;
	if (atomic_read(&d->msis) != EXPECT_MSIS) {
		snprintf(reason, sizeof(reason), "MSI count %d, want %d", atomic_read(&d->msis), EXPECT_MSIS);
		ret = -EIO;
		goto fail_irq;
	}
	printk(KERN_EMERG "GUEST: PASS (carc_ref_drv: %d checks, %d MSIs)\n", d->checks, atomic_read(&d->msis));
	return 0;
fail_irq:
	free_irq(pci_irq_vector(pdev, 0), d);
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
