#!/usr/bin/env bash
# Installs what a build of the four crates needs in a Debian 13 container, Rust apart.
set -euo pipefail

export DEBIAN_FRONTEND=noninteractive
apt-get -o Acquire::Retries=3 update
apt-get -o Acquire::Retries=3 install -y --no-install-recommends \
  build-essential ca-certificates curl git lld pkg-config \
  qt6-base-dev qt6-declarative-dev qt6-declarative-dev-tools \
  libgtk-4-dev libadwaita-1-dev
