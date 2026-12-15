#!/usr/bin/env bash
# Prints the version the packages are built as.
#
#   ci/package-version.sh            -> 0.1.0               (the version of Cargo.toml)
#   ci/package-version.sh snapshot   -> git20261215.d49b5d4, or nothing on a commit tagged
#                                       v<version>
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }

case "${1:-}" in
  "")
    echo "$version" ;;
  snapshot)
    if git describe --exact-match --tags --match "v$version" >/dev/null 2>&1; then
      exit 0
    fi
    echo "git$(git log -1 --format=%cd --date=format:%Y%m%d).$(git rev-parse --short=7 HEAD)" ;;
  *)
    echo "usage: $0 [snapshot]" >&2; exit 2 ;;
esac
