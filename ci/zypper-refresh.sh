#!/usr/bin/env bash
# Inside an openSUSE container, reads its repositories: more than once if it
# takes that. While a new Tumbleweed is being published, some of the files its
# index names are missing from the servers, for minutes or for hours. Then the
# packages come from openSUSE's archive, which keeps the last snapshots whole:
# from the one the container itself was made of.
set -euo pipefail

refresh() { zypper --non-interactive --gpg-auto-import-keys refresh; }

for pause in 30 60 0; do
  refresh && exit 0
  sleep "$pause"
done

# shellcheck source=/dev/null
. /etc/os-release
[ "$ID" = opensuse-tumbleweed ] || exit 1
main=()
while IFS='|' read -r _ alias _ _ _ _ uri; do
  [[ $uri == */tumbleweed/repo/oss/* ]] && main+=("${alias// /}")
done < <(zypper --non-interactive repos --uri)
[ ${#main[@]} -gt 0 ] || exit 1
echo "The repository of Tumbleweed is not whole: taking the snapshot $VERSION_ID from the archive"
zypper --non-interactive modifyrepo --disable "${main[@]}"
zypper --non-interactive addrepo "http://download.opensuse.org/history/$VERSION_ID/tumbleweed/repo/oss/" archive
refresh
