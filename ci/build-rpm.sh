#!/usr/bin/env bash
# Builds the packages of Fedora or openSUSE of the current commit inside a container of it, from the
# repository mounted as the working directory, and writes them to dist/.
#
#   ci/build-rpm.sh <suffix>
#
# <suffix> names the distribution in the release of the package: fc45, leap16.0, tumbleweed. Fedora says
# its own, and it must be that. A commit that is no release comes before the release it leads to:
# 0.1.0~git20261215.d49b5d4-1.fc45.
set -euo pipefail

suffix="$1"
if command -v zypper >/dev/null; then
  ci/zypper-refresh.sh
  # The image of Tumbleweed is older than its repository: all of it from one snapshot.
  [ "$suffix" != tumbleweed ] || zypper --non-interactive dist-upgrade
  zypper --non-interactive install rpm-build rpmlint git tar gzip findutils
else
  dnf -y install rpm-build rpmlint git 'dnf-command(builddep)'
  test "$(rpm --eval '%{?dist}')" = ".$suffix"
fi
# The checkout belongs to another user, not to root.
git config --global --add safe.directory "$PWD"

version=$(ci/package-version.sh)
snapshot=$(ci/package-version.sh snapshot)
top=$(mktemp -d)
defines=(--define "_topdir $top" --define "dist .$suffix")
[ -z "$snapshot" ] || defines+=(--define "snapshot $snapshot")
full="$version${snapshot:+~$snapshot}"
mkdir -p "$top/SOURCES"
git archive --format=tar.gz --prefix="ups-gui-$full/" -o "$top/SOURCES/ups-gui-$full.tar.gz" HEAD

spec=packaging/rpm/ups-gui.spec
if command -v zypper >/dev/null; then
  rpmspec -q --buildrequires "${defines[@]}" "$spec" | tr '\n' '\0' |
    xargs -0 zypper --non-interactive install
else
  dnf -y builddep "${defines[@]}" "$spec"
fi
rpmbuild -bb "${defines[@]}" "$spec"

rpms=("$top"/RPMS/*/*.rpm)
for rpm in "${rpms[@]}"; do
  rpm -qip "$rpm"
  rpm -qlp "$rpm"
  rpm -qp --requires --recommends "$rpm"
done
# openSUSE has its own list of the polkit actions and the services it has looked at: ours are not in
# it, and what its rpmlint says is only shown.
lint=(rpmlint --rpmlintrc packaging/rpm/ups-gui.rpmlintrc "${rpms[@]}")
if command -v zypper >/dev/null; then "${lint[@]}" || true; else "${lint[@]}"; fi

mkdir -p dist
cp "${rpms[@]}" dist/
