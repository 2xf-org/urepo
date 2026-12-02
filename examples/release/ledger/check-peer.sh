#!/bin/sh
# Stands for a suite that checks this ledger against the gateway at $UREPO_PEER_COMMIT.
set -eu
echo "checking the ledger against the gateway at ${UREPO_PEER_COMMIT:-no commit}"
