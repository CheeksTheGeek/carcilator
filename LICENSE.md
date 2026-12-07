# Licence

This repository contains code under two licences.

## 1. GPL-3.0-or-later: the pcieVhost port and the USB 3 PIPE PHY

The `pcie-*` and `pcievhost*` crates below are a Rust port of, or are built on, [pcieVhost](https://github.com/wyvernSemi/pcievhost) (Copyright Simon Southwell), which is licensed under the GNU General Public License, version 3 or later; they are distributed under the same licence. `crates/usb3-pipe` (the PIPE 7.1 USB-mode PHY model and checker) is written in this repository from the PIPE and USB 3.2 specifications; its owner has placed it under the GPL too, and it depends on no proprietary crate (it carries its own 8b/10b and compliance-pattern primitives; `usb3-pipe-carc` bridges to the proprietary `usb3` types). No GPL crate depends on a proprietary one (`tools/license/test.sh` enforces that and that this list equals the crates whose manifests say `GPL-3.0-or-later`); proprietary crates may depend on GPL ones.

- `crates/pcievhost`
- `crates/pcievhost-cref`
- `crates/pcievhost-scenarios`
- `crates/pcie-pipe`
- `crates/pcie-pipe-carc`
- `crates/pcievhost-carc`
- `crates/pcie-flit-phy`
- `crates/usb3-pipe`
- any other file carrying an `SPDX-License-Identifier: GPL-3.0-or-later` header

Those crates' manifests declare `license = "GPL-3.0-or-later"`. The full licence text is at <https://www.gnu.org/licenses/gpl-3.0.html>.

## 2. Proprietary: everything else

Copyright (c) 2026 Chaitanya Sharma. All rights reserved.

All other files in this repository are proprietary and confidential. This includes every other crate (`license = "LicenseRef-Proprietary"`), the SystemVerilog references under `rtl/`, the tools under `tools/` and the documents under `docs/`. No licence is granted to use, copy, modify or distribute them without the copyright holder's written permission.

## 3. Third-party material

- **Standards documents** (JEDEC, PCI-SIG, USB-IF, CXL Consortium, VESA, IEEE, SD Association and others) are not included. Rule tables quote short passages with clause citations for reference only. The standards remain the property of their owners.
- **Open-source designs** exercised by `tools/oss/` are fetched at run time and are not part of this repository.
