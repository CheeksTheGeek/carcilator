#!/bin/sh
# Golden for a self-checking probe: every CHK id must print PASS, in source order (written from the LRM, not from a simulator).
for f in "$@"; do grep -o 'CHK("[^"]*"' "$f" | sed 's/CHK("\(.*\)"/PASS \1/' > "${f%.sv}.exp"; done
