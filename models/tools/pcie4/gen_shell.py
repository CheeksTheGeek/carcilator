#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the pcie4_uscale_plus-shaped transaction-level shell (docs/design/pcie-tl-shell.md, decision TL1).

Usage: gen_shell.py <ip.xci | config.json> <out.sv>

The input is the user's Vivado .xci (JSON: ip_inst.parameters.component_parameters) or a flat JSON object with the same
parameter names (tools/pcie4/samples/*.json). The output module has the user's IP module name (Component_Name) and EXACTLY
the port list of docs/ref/pcie4_uscale_plus_ports.md for the configured AXI width (generated from that table; the serial
lanes pci_exp_* are as wide as the configured link), containing user_clk generation at axisten_freq, the sys_reset
polarity, the tie-offs below, and the Pcie4Core foreign instance (crate pcie4-carc) with the configuration as parameters.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TABLE = os.path.join(HERE, '..', '..', 'docs', 'ref', 'pcie4_uscale_plus_ports.md')
WIDTHS = (64, 128, 256, 512)


def port_table(path=TABLE):
    """[(name, dir, {64: w, 128: w, 256: w, 512: w})] in table order."""
    rows = []
    for line in open(path):
        m = re.match(r'\|\s*`(\w+)`\s*\|\s*(input|output|inout)\s*\|((?:\s*\d+\s*\|){4})\s*$', line)
        if m:
            ws = [int(x) for x in m.group(3).split('|') if x.strip()]
            rows.append((m.group(1), m.group(2), dict(zip(WIDTHS, ws))))
    if len(rows) != 137:
        raise SystemExit(f'gen_shell: {path}: expected 137 port rows, parsed {len(rows)}')
    return rows


# Outputs the Pcie4Core foreign module drives (connected straight through).
CORE_OUTPUTS = [
    'user_lnk_up', 'user_reset',
    'm_axis_cq_tdata', 'm_axis_cq_tkeep', 'm_axis_cq_tlast', 'm_axis_cq_tuser', 'm_axis_cq_tvalid',
    'm_axis_rc_tdata', 'm_axis_rc_tkeep', 'm_axis_rc_tlast', 'm_axis_rc_tuser', 'm_axis_rc_tvalid',
    's_axis_cc_tready', 's_axis_rq_tready',
    'pcie_rq_seq_num0', 'pcie_rq_seq_num_vld0', 'pcie_rq_tag0', 'pcie_rq_tag_vld0', 'pcie_rq_tag_av',
    'pcie_tfc_nph_av', 'pcie_tfc_npd_av', 'pcie_cq_np_req_count',
    'cfg_phy_link_down', 'cfg_phy_link_status', 'cfg_negotiated_width', 'cfg_current_speed', 'cfg_max_payload',
    'cfg_max_read_req', 'cfg_function_status', 'cfg_ltssm_state', 'cfg_rcb_status', 'cfg_bus_number',
    'cfg_mgmt_read_data', 'cfg_mgmt_read_write_done',
    'cfg_interrupt_msi_enable', 'cfg_interrupt_msi_mmenable', 'cfg_interrupt_msi_sent', 'cfg_interrupt_msi_fail',
    'cfg_interrupt_sent', 'cfg_flr_in_process',
    'cfg_fc_ph', 'cfg_fc_pd', 'cfg_fc_nph', 'cfg_fc_npd', 'cfg_fc_cplh', 'cfg_fc_cpld',
]
# Inputs the core reads.
CORE_INPUTS = [
    'm_axis_cq_tready', 'm_axis_rc_tready',
    's_axis_cc_tdata', 's_axis_cc_tkeep', 's_axis_cc_tlast', 's_axis_cc_tuser', 's_axis_cc_tvalid',
    's_axis_rq_tdata', 's_axis_rq_tkeep', 's_axis_rq_tlast', 's_axis_rq_tuser', 's_axis_rq_tvalid',
    'pcie_cq_np_req',
    'cfg_mgmt_addr', 'cfg_mgmt_write', 'cfg_mgmt_write_data', 'cfg_mgmt_byte_enable', 'cfg_mgmt_read',
    'cfg_mgmt_debug_access', 'cfg_interrupt_msi_int',
    'cfg_interrupt_int', 'cfg_flr_done', 'cfg_dsn', 'cfg_fc_sel',
]
# The MSI-X external-table interface (PG213 section 5.6). The Vivado-generated port table has no MSI-X ports (it was generated with
# MSI-X off), so the shell adds this group, in this order after the table's 137 ports, only when pf0_msix_enabled is true.
MSIX_ROWS = [
    ('cfg_interrupt_msix_enable', 'output', 4), ('cfg_interrupt_msix_mask', 'output', 4),
    ('cfg_interrupt_msix_vf_enable', 'output', 252), ('cfg_interrupt_msix_vf_mask', 'output', 252),
    ('cfg_interrupt_msix_address', 'input', 64), ('cfg_interrupt_msix_data', 'input', 32),
    ('cfg_interrupt_msix_int', 'input', 1), ('cfg_interrupt_msix_vec_pending', 'input', 2),
    ('cfg_interrupt_msix_vec_pending_status', 'output', 1),
]
MSIX_CORE_OUTPUTS = ['cfg_interrupt_msix_enable', 'cfg_interrupt_msix_mask']
MSIX_CORE_INPUTS = ['cfg_interrupt_msix_address', 'cfg_interrupt_msix_data', 'cfg_interrupt_msix_int']
MSIX_TIED = {
    'cfg_interrupt_msix_vf_enable': 'no SR-IOV',
    'cfg_interrupt_msix_vf_mask': 'no SR-IOV',
    'cfg_interrupt_msix_vec_pending_status': 'the table and PBA are in the application (external interface): no pending bit in the core',
}
MSIX_UNREAD = {'cfg_interrupt_msix_vec_pending': 'the table and PBA are in the application (external interface)'}
# Outputs generated in the shell's own SV.
SV_OUTPUTS = {
    'user_clk': 'free-running at axisten_freq',
    'phy_rdy_out': 'high once sys_reset is released',
}
# Every other output: (tie value, why). The value is the PG213 reset value (all are 0).
TIED = {
    'pci_exp_txn': 'the link is inside the core (two engines exchanging lanes in Rust)',
    'pci_exp_txp': 'the link is inside the core',
    'pcie_rq_seq_num1': 'second echo of a cycle: the core reports every echo on seq_num0, one per cycle',
    'pcie_rq_seq_num_vld1': 'see pcie_rq_seq_num1',
    'pcie_rq_tag1': 'second tag of a cycle: the core reports every tag on tag0, one per cycle',
    'pcie_rq_tag_vld1': 'see pcie_rq_tag1',
    'cfg_function_power_state': 'D0_uninitialized; power management is not modelled',
    'cfg_vf_status': 'no SR-IOV',
    'cfg_vf_power_state': 'no SR-IOV',
    'cfg_link_power_state': 'L0 (ASPM / L1 not modelled)',
    'cfg_err_cor_out': 'error reporting outputs not modelled',
    'cfg_err_nonfatal_out': 'error reporting outputs not modelled',
    'cfg_err_fatal_out': 'error reporting outputs not modelled',
    'cfg_local_error_valid': 'local error reporting not modelled',
    'cfg_local_error_out': 'local error reporting not modelled',
    'cfg_rx_pm_state': 'L0s not modelled',
    'cfg_tx_pm_state': 'L0s not modelled',
    'cfg_obff_enable': 'OBFF disabled',
    'cfg_pl_status_change': 'root-port only',
    'cfg_tph_requester_enable': 'TPH not modelled',
    'cfg_tph_st_mode': 'TPH not modelled',
    'cfg_vf_tph_requester_enable': 'no SR-IOV',
    'cfg_vf_tph_st_mode': 'no SR-IOV',
    'cfg_msg_received': 'the receive-message interface is disabled: received messages are consumed by the core',
    'cfg_msg_received_data': 'receive-message interface disabled',
    'cfg_msg_received_type': 'receive-message interface disabled',
    'cfg_msg_transmit_done': 'the transmit-message interface is not modelled (a request never completes)',
    'cfg_power_state_change_interrupt': 'power management not modelled',
    'cfg_vf_flr_in_process': 'no SR-IOV',
    'cfg_interrupt_msi_mask_update': 'MSI per-vector masking is not offered',
    'cfg_interrupt_msi_data': 'MSI per-vector masking is not offered: the mask register reads 0',
    'cfg_hot_reset_out': 'hot reset not modelled',
}
# Inputs nothing reads (documented in the header).
UNREAD = {
    'pci_exp_rxn': 'the link is inside the core', 'pci_exp_rxp': 'the link is inside the core',
    'sys_clk': 'user_clk is generated from axisten_freq', 'sys_clk_gt': 'no GT model',
    'cfg_msg_transmit': 'transmit-message interface not modelled', 'cfg_msg_transmit_type': '-',
    'cfg_msg_transmit_data': '-',
    'cfg_power_state_change_ack': 'power management not modelled', 'cfg_err_cor_in': 'AER not modelled',
    'cfg_err_uncor_in': 'AER not modelled', 'cfg_vf_flr_func_num': 'no SR-IOV',
    'cfg_vf_flr_done': 'no SR-IOV', 'cfg_link_training_enable': 'the link always trains',
    'cfg_interrupt_pending': 'the Status register interrupt bit is not modelled',
    'cfg_interrupt_msi_select': 'no per-vector mask to select',
    'cfg_interrupt_msi_pending_status': 'no per-vector pending bits',
    'cfg_interrupt_msi_pending_status_data_enable': '-', 'cfg_interrupt_msi_pending_status_function_num': '-',
    'cfg_interrupt_msi_attr': 'MSI writes use attribute 0', 'cfg_interrupt_msi_tph_present': 'TPH not modelled',
    'cfg_interrupt_msi_tph_type': '-', 'cfg_interrupt_msi_tph_st_tag': '-',
    'cfg_interrupt_msi_function_number': 'PF0 only', 'cfg_pm_aspm_l1_entry_reject': 'ASPM not modelled',
    'cfg_pm_aspm_tx_l0s_entry_disable': 'ASPM not modelled', 'cfg_config_space_enable': 'config space always enabled',
    'cfg_req_pm_transition_l23_ready': 'power management not modelled', 'cfg_hot_reset_in': 'root-port only',
    'cfg_ds_port_number': 'root-port/switch only', 'cfg_ds_bus_number': '-', 'cfg_ds_device_number': '-',
    'cfg_mgmt_function_number': 'PF0 only',
}
SV_INPUTS = {'sys_reset': 'polarity from sys_reset_polarity; held engines in reset while asserted'}


def load(path):
    d = json.load(open(path))
    if isinstance(d, dict) and 'ip_inst' in d:
        cp = d['ip_inst']['parameters']['component_parameters']
        out = {}
        for k, v in cp.items():
            e = v[0] if isinstance(v, list) and v else v
            if isinstance(e, dict):
                if e.get('enabled') is False:
                    continue  # not applicable in this configuration
                out[k] = e.get('value')
        return out
    if not isinstance(d, dict):
        raise SystemExit(f'gen_shell: {path}: neither an .xci nor a JSON object')
    return {k: (v if isinstance(v, str) else json.dumps(v) if not isinstance(v, (int, float, bool)) else v) for k, v in d.items()}


def truthy(v):
    return str(v).lower() in ('true', '1', 'yes')


def hexv(v, default):
    if v is None:
        return default
    s = str(v).strip().lower()
    if s.startswith('0x'):
        s = s[2:]
    return int(s, 16)


def bar(c, i):
    p = f'pf0_bar{i}_'
    if not truthy(c.get(p + 'enabled', 'true' if i == 0 else 'false')):
        return 0, 0
    ty = str(c.get(p + 'type', 'Memory'))
    if ty in ('N/A', ''):
        return 0, 0
    scale = {'Bytes': 1, 'Kilobytes': 1 << 10, 'Megabytes': 1 << 20, 'Gigabytes': 1 << 30,
             'Terabytes': 1 << 40, 'Petabytes': 1 << 50}[str(c.get(p + 'scale', 'Kilobytes'))]
    size = int(c.get(p + 'size', 128)) * scale
    flags = (1 if truthy(c.get(p + '64bit', 'false')) else 0) | (2 if truthy(c.get(p + 'prefetchable', 'false')) else 0)
    if ty.lower().startswith('i'):
        flags = 4
    return size, flags


def config(c):
    """The Pcie4Core parameters from the IP configuration."""
    errs = []
    name = c.get('Component_Name') or 'pcie4_uscale_plus_0'
    if not re.fullmatch(r'[A-Za-z_]\w*', name):
        errs.append(f'Component_Name {name!r} is not a module name')
    dpt = c.get('device_port_type', 'PCI_Express_Endpoint_device')
    if dpt != 'PCI_Express_Endpoint_device':
        errs.append(f'device_port_type {dpt}: only the endpoint is modelled')
    w = int(str(c.get('axisten_if_width', '64_bit')).split('_')[0])
    if w not in WIDTHS:
        errs.append(f'axisten_if_width {w}')
    lw = int(str(c.get('PL_LINK_CAP_MAX_LINK_WIDTH', 'X1')).lstrip('Xx'))
    speed = str(c.get('PL_LINK_CAP_MAX_LINK_SPEED', '8.0_GT/s'))
    # (the pcie4_uscale_plus block has 2.5..16 GT/s; 32/64/128/256 GT/s are accepted for forward use, the 2-bit cfg_current_speed
    # port then saturates at 11)
    gen = {'2.5_GT/s': 1, '5.0_GT/s': 2, '8.0_GT/s': 3, '16.0_GT/s': 4, '32.0_GT/s': 5, '64.0_GT/s': 6, '128.0_GT/s': 7, '256.0_GT/s': 8}.get(speed)
    if gen is None:
        errs.append(f'PL_LINK_CAP_MAX_LINK_SPEED {speed}')
        gen = 3
    freq = float(c.get('axisten_freq', 250))
    # straddle bits of the Pcie4Core STRADDLE parameter: 1 CQ, 2 CC, 4 RQ (512 bits), 8 RC (256/512), 16 RC 4-TLP (512)
    straddle = 0
    if w == 512:
        for k, b in (('AXISTEN_IF_EXT_512_CQ_STRADDLE', 1), ('AXISTEN_IF_EXT_512_CC_STRADDLE', 2),
                     ('AXISTEN_IF_EXT_512_RQ_STRADDLE', 4), ('AXISTEN_IF_EXT_512_RC_STRADDLE', 8),
                     ('AXISTEN_IF_EXT_512_RC_4TLP_STRADDLE', 8 | 16)):
            if truthy(c.get(k, 'false')):
                straddle |= b
    if w == 256 and truthy(c.get('AXISTEN_IF_RC_STRADDLE', 'false')):
        straddle |= 8
    msix = truthy(c.get('pf0_msix_enabled', 'false'))
    # (the IP names a BIR "BAR_0" or, for a 64-bit BAR pair, "BAR_5:4": the BIR is the lower BAR of the pair; stripping the
    # non-digits gave 54 for the latter, found running verilog-pcie's AU250 example, whose MSI-X table is in BAR_5:4)
    bir = lambda k: min(int(x) for x in re.findall(r'\d+', str(c.get(k, '0'))) or ['0'])
    al = lambda k: 1 if 'address' in str(c.get(k, 'DWORD_Aligned')).lower() else 0
    if 'PF0_CLASS_CODE' in c:
        cls = hexv(c['PF0_CLASS_CODE'], 0x058000)
    else:
        cls = (hexv(c.get('pf0_class_code_base'), 0x05) << 16 | hexv(c.get('pf0_class_code_sub'), 0x80) << 8
               | hexv(c.get('pf0_class_code_interface'), 0))
    # straddle works only with Dword-aligned payloads (PG213 3.4): CQ/CC straddle needs the CQ/CC pair Dword-aligned, RQ/RC straddle
    # the RQ/RC pair
    if straddle & (1 | 2) and al('AXISTEN_IF_CQ_ALIGNMENT_MODE'):
        errs.append('CQ/CC straddle needs AXISTEN_IF_CQ_ALIGNMENT_MODE = DWORD_Aligned (PG213 3.4: straddle works only in Dword-aligned mode)')
    if straddle & (4 | 8 | 16) and al('AXISTEN_IF_RQ_ALIGNMENT_MODE'):
        errs.append('RQ/RC straddle needs AXISTEN_IF_RQ_ALIGNMENT_MODE = DWORD_Aligned (PG213 3.4: straddle works only in Dword-aligned mode)')
    mmc = str(c.get('PF0_MSI_CAP_MULTIMSGCAP', '1_vector')).split('_')[0]
    mps = int(str(c.get('pf0_dev_cap_max_payload', '1024_bytes')).split('_')[0])
    p = {
        'AXI_WIDTH': w, 'CQ_ALIGN_ADDR': al('AXISTEN_IF_CQ_ALIGNMENT_MODE'), 'RQ_ALIGN_ADDR': al('AXISTEN_IF_RQ_ALIGNMENT_MODE'),
        'STRADDLE': straddle, 'LINK_WIDTH': lw, 'LINK_GEN': gen, 'USER_CLK_KHZ': int(round(freq * 1000)),
        'CLIENT_TAG': 1 if truthy(c.get('axisten_if_enable_client_tag', 'false')) else 0,
        'VENDOR_ID': hexv(c.get('vendor_id', c.get('PF0_VENDOR_ID')), 0x10ee), 'DEVICE_ID': hexv(c.get('PF0_DEVICE_ID'), 0x9031),
        'SUBSYS_VENDOR_ID': hexv(c.get('PF0_SUBSYSTEM_VENDOR_ID'), 0x10ee), 'SUBSYS_ID': hexv(c.get('PF0_SUBSYSTEM_ID'), 0x0007),
        'CLASS_CODE': cls, 'REVISION_ID': hexv(c.get('PF0_REVISION_ID'), 0),
        'MSI_ENABLE': 1 if truthy(c.get('pf0_msi_enabled', 'true')) else 0,
        'MSI_MMC': int(mmc).bit_length() - 1 if mmc.isdigit() else 0,
        # MSI-X (names as the IP's): PF0_MSIX_CAP_TABLE_SIZE is the capability's Table Size field (vectors - 1, hex);
        # BIR is the BAR index (BAR_0 or 0), the offsets are hex byte offsets (8-byte aligned)
        'MSIX_ENABLE': 1 if msix else 0,
        'MSIX_TABLE_SIZE': hexv(c.get('PF0_MSIX_CAP_TABLE_SIZE'), 0) + 1,
        'MSIX_TABLE_BIR': bir('PF0_MSIX_CAP_TABLE_BIR'), 'MSIX_TABLE_OFFSET': hexv(c.get('PF0_MSIX_CAP_TABLE_OFFSET'), 0),
        'MSIX_PBA_BIR': bir('PF0_MSIX_CAP_PBA_BIR'), 'MSIX_PBA_OFFSET': hexv(c.get('PF0_MSIX_CAP_PBA_OFFSET'), 0),
        'INTX_PIN': {'INTA': 1, 'INTB': 2, 'INTC': 3, 'INTD': 4}.get(str(c.get('PF0_INTERRUPT_PIN', 'NONE')).upper(), 0),
        'DSN_ENABLE': 1 if truthy(c.get('pf0_dsn_cap_enable', 'false')) else 0,
        'MAX_PAYLOAD_CAP': {128: 0, 256: 1, 512: 2, 1024: 3}.get(mps, 3),
        'EXT_TAG': 1 if truthy(c.get('extended_tag_field', 'true')) else 0,
        # FLR guard (user_clk cycles cfg_flr_in_process may stay high without cfg_flr_done; 0 = unbounded); not an IP parameter
        'FLR_TIMEOUT': int(c.get('FLR_TIMEOUT', 100000)),
    }
    # Offset of the PCI Express capability in the configuration space, a shell option (not an IP property): 0x60 (default, the layout the
    # recorded traces have) or 0x70, the layout of PG213 Table 2 (PM 0x40, MSI 0x48, MSI-X 0x60, PCI Express 0x70). Emitted only when set.
    if c.get('PCIE_CAP_OFFSET') is not None:
        off = int(str(c['PCIE_CAP_OFFSET']), 0)
        if off not in (0x60, 0x70):
            errs.append(f'PCIE_CAP_OFFSET {c["PCIE_CAP_OFFSET"]}: 0x60 or 0x70')
        p['PCIE_CAP_OFFSET'] = off
    for i in range(6):
        s, f = bar(c, i)
        p[f'BAR{i}_SIZE'], p[f'BAR{i}_FLAGS'] = s, f
    half_ps = 1e6 / (2 * freq)
    if abs(half_ps - round(half_ps)) > 1e-9:
        errs.append(f'axisten_freq {freq} MHz: half period {half_ps} ps is not a whole number of ps')
    if lw not in (1, 2, 4, 8, 16):
        errs.append(f'PL_LINK_CAP_MAX_LINK_WIDTH X{lw}')
    return name, w, lw, int(round(half_ps)), p, str(c.get('sys_reset_polarity', 'ACTIVE_LOW')), errs


def decl(d, wd):
    return f'{d} wire' + (f' [{wd - 1}:0]' if wd > 1 else '')


def generate(cfg_path, out_path, table=TABLE):
    c = load(cfg_path)
    name, w, lw, half, p, pol, errs = config(c)
    if errs:
        for e in errs:
            print(f'gen_shell: {cfg_path}: {e}', file=sys.stderr)
        raise SystemExit(2)
    rows = port_table(table)
    msix = bool(p['MSIX_ENABLE'])
    CORE_OUT, CORE_IN, TIED_, UNREAD_ = list(CORE_OUTPUTS), list(CORE_INPUTS), dict(TIED), dict(UNREAD)
    if msix:
        rows = rows + [(n, d, {k: wd for k in WIDTHS}) for n, d, wd in MSIX_ROWS]
        CORE_OUT += MSIX_CORE_OUTPUTS
        CORE_IN += MSIX_CORE_INPUTS
        TIED_.update(MSIX_TIED)
        UNREAD_.update(MSIX_UNREAD)
    width = {n: (lw if n.startswith('pci_exp_') else ws[w]) for n, _, ws in rows}
    dirs = {n: d for n, d, _ in rows}
    # every port is accounted for exactly once
    for n, d, _ in rows:
        sets = [n in CORE_OUT, n in SV_OUTPUTS, n in TIED_] if d == 'output' else [n in CORE_IN, n in UNREAD_, n in SV_INPUTS]
        if sum(sets) != 1:
            raise SystemExit(f'gen_shell: port {n} ({d}) is {"unaccounted for" if sum(sets) == 0 else "claimed twice"}')
    for n in CORE_OUT + CORE_IN + list(TIED_) + list(UNREAD_) + list(SV_OUTPUTS) + list(SV_INPUTS):
        if n not in dirs:
            raise SystemExit(f'gen_shell: {n} is not a port of the table')
    L = []
    L.append(f'// {name}: pcie4_uscale_plus-shaped transaction-level shell for Carcilator. GENERATED by tools/pcie4/gen_shell.py')
    L.append(f'// from {os.path.basename(cfg_path)}; do not edit. Copyright (c) 2026 Chaitanya Sharma. All rights reserved. '
             'Proprietary and confidential.')
    L.append('//')
    st = p['STRADDLE']
    st_txt = ', '.join(n for b, n in ((1, 'CQ'), (2, 'CC'), (4, 'RQ'), (8, 'RC')) if st & b) or 'none'
    if st & 16:
        st_txt += ' (RC 4-TLP)'
    L.append(f'// Straddle: {st_txt}.')
    L.append(f'// Configuration: {w}-bit AXI4-Stream, x{lw} at {["", "2.5", "5.0", "8.0", "16.0", "32.0", "64.0", "128.0", "256.0"][p["LINK_GEN"]]} GT/s, '
             f'user_clk {p["USER_CLK_KHZ"] / 1000:g} MHz, CQ/CC {"address" if p["CQ_ALIGN_ADDR"] else "DWORD"}-aligned, '
             f'RQ/RC {"address" if p["RQ_ALIGN_ADDR"] else "DWORD"}-aligned, {"client" if p["CLIENT_TAG"] else "core"} tags.')
    L.append('// Behind the ports: crates/pcie4-carc (Pcie4Core, a Carcilator foreign module): the endpoint engine (the hard')
    L.append('// block) linked to a root-complex engine running the host program chosen with +PCIE4_HOST=<name>.')
    L.append('//')
    L.append('// Outputs tied to their PG213 reset value (0):')
    for n in [r[0] for r in rows if r[0] in TIED_]:
        L.append(f'//   {n:<34} {TIED_[n]}')
    L.append('// Inputs not read:')
    for n in [r[0] for r in rows if r[0] in UNREAD_]:
        L.append(f'//   {n:<46} {UNREAD_[n]}')
    L.append('')
    L.append('`timescale 1ps/1ps')
    L.append('')
    core_ports = [('input', 'user_clk', 1), ('input', 'sys_reset_n', 1)]
    core_ports += [('input', n, width[n]) for n in CORE_IN]
    core_ports += [('output', n, width[n]) for n in CORE_OUT]
    L.append('(* carc_foreign = "pcie4_carc::Pcie4Core", carc_clock = "user_clk" *)')
    L.append(f'module {name}_core')
    L.append('#(')
    plist = list(p.items())
    for k, (pn, pv) in enumerate(plist):
        L.append(f'  parameter longint {pn} = {pv}' + (',' if k + 1 < len(plist) else ''))
    L.append(')')
    L.append('(')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'  {decl(d, wd)} {n}' + (',' if k + 1 < len(core_ports) else ''))
    L.append(');')
    L.append('endmodule')
    L.append('')
    L.append(f'module {name} (')
    for k, (n, d, _) in enumerate(rows):
        L.append(f'  {decl(d, width[n])} {n}' + (',' if k + 1 < len(rows) else ''))
    L.append(');')
    L.append('')
    L.append(f'  // user_clk: free-running at {p["USER_CLK_KHZ"] / 1000:g} MHz')
    L.append('  reg user_clk_r = 1\'b0;')
    L.append(f'  always #{half} user_clk_r = ~user_clk_r;')
    L.append('  assign user_clk = user_clk_r;')
    L.append(f'  // sys_reset ({pol}): the engines are held in reset while it is asserted')
    L.append('  wire sys_reset_n = ' + ('sys_reset === 1\'b1' if pol == 'ACTIVE_LOW' else 'sys_reset === 1\'b0') + ';')
    L.append('  assign phy_rdy_out = sys_reset_n;')
    L.append('')
    L.append(f'  {name}_core #(')
    for k, (pn, _) in enumerate(plist):
        L.append(f'    .{pn}({p[pn]})' + (',' if k + 1 < len(plist) else ''))
    L.append('  ) core (')
    for k, (d, n, wd) in enumerate(core_ports):
        L.append(f'    .{n}({n})' + (',' if k + 1 < len(core_ports) else ''))
    L.append('  );')
    L.append('')
    for n in [r[0] for r in rows if r[0] in TIED_]:
        L.append(f'  assign {n} = {width[n]}\'d0;')
    L.append('endmodule')
    with open(out_path, 'w') as f:
        f.write('\n'.join(L) + '\n')
    # re-check the generated text against the ports table (tie-offs, unread inputs, core port directions/widths)
    sys.path.insert(0, HERE)   # (python3 -I: the script's own directory is not on the path)
    from check_ports import check_ties
    bad = check_ties(out_path, w, lw, msix)
    if bad:
        for e in bad:
            print(f'gen_shell: {out_path}: tie-off check: {e}', file=sys.stderr)
        raise SystemExit(2)
    return name, w


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    n, w = generate(sys.argv[1], sys.argv[2])
    print(f'gen_shell: {sys.argv[2]}: module {n}, {w}-bit')
