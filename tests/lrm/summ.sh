#!/bin/bash
# summ.sh: filter judge output to non-PASS verdicts
awk '$3!="PASS"'
