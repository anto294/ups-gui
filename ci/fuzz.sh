#!/usr/bin/env bash
# Fuzzes the reader of what a server answers, for a minute or for the seconds given. It needs a
# nightly compiler and cargo-fuzz.
set -euo pipefail
cd "$(dirname "$0")/.."

# The target builds the versions ups-gui ships.
cp Cargo.lock fuzz/Cargo.lock
mkdir -p fuzz/corpus/upsd_answers
# What is found goes in the corpus; the seeds, real answers to start from, are only read.
cargo +nightly fuzz run upsd_answers fuzz/corpus/upsd_answers fuzz/seeds -- \
  -max_total_time="${1:-60}" -max_len=4096
