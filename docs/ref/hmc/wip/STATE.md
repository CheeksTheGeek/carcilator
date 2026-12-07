# hmc-ocapi lane state (resume note)

Lane: hmc-ocapi. Worktree branch of /root/lab/carc-models. Scratch: /mnt/bulk/carc-scratch-models/hmc-ocapi (tmp, oss clones, out). Target dirs: /mnt/bulk/carc-target/hmc-ocapi*.

Specs extracted: /mnt/ssd/carc-models-specs/{hmc,opencapi}/*.txt. docs/ref/hmc/README.md is the cited extraction of HMC 2.1 (read it instead of the spec).
OSS pins (cloned by /mnt/bulk/carc-scratch-models/hmc-ocapi/clone.sh, outside the repo):
 - openhmc unihd-cag/openhmc 0cf58e2f60c79aa64d35650b6e30e4d5c13e4a78 (HMC rev 1.1 host controller: FPW flits/cycle AXI + lane words, rf_* register port)
 - ocapi_client OpenCAPI/OpenCAPI3.0_Client_RefDesign 57d16f346933fd77cb3cc41f85bf7dd0c70b1b16 (dlx/ + tlx/, TL/DL of Power9 OC link)

Plan order: HMC (crate hmc, hmc-carc, rtl/hmc_ref, tools/hmc, docs/ref/hmc, tools/oss/hmc_openhmc.sh) then OpenCAPI (crate ocapi, ocapi-carc, rtl/ocapi_ref, tools/ocapi, docs/ref/opencapi, tools/oss/ocapi_client.sh).

Status log (newest last):
- spec read, README written.
