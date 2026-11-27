# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# Out-of-tree build of the guest test driver against the host's PVE kernel headers. Sources are copied to $(BUILD) so the
# build products never land in the source tree. Usage: make -C tools/guest [BUILD=/mnt/bulk/carc-scratch-models/guestmod]
KVER ?= 7.0.6-2-pve
KDIR ?= /lib/modules/$(KVER)/build
BUILD ?= /mnt/bulk/carc-scratch-models/guestmod

all: $(BUILD)/carc_ref_drv.ko

$(BUILD)/carc_ref_drv.ko: carc_ref_drv.c Kbuild
	mkdir -p $(BUILD)
	cp carc_ref_drv.c Kbuild $(BUILD)/
	$(MAKE) -C $(KDIR) M=$(BUILD) modules

clean:
	rm -rf $(BUILD)

.PHONY: all clean
