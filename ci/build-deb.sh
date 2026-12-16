#!/usr/bin/env bash
# Builds the Debian packages of the current commit inside a Debian or Ubuntu container, from the
# repository mounted as the working directory, and writes them to dist/.
#
#   ci/build-deb.sh <suffix>
#
# <suffix> names the distribution in the version (debian13, ubuntu24.04, ubuntu26.04):
# 0.1.0-1~debian13. A commit that is no release comes before the release it leads to:
# 0.1.0~git20261215.d49b5d4-1~debian13.
set -euo pipefail

suffix="$1"
case "$suffix" in
  # No Kirigami for Qt 6 there: the window of GNOME only.
  ubuntu24.04) export DEB_BUILD_PROFILES=pkg.ups-gui.nokde ;;
esac
export DEBIAN_FRONTEND=noninteractive

apt-get update
apt-get install -y --no-install-recommends \
  build-essential devscripts equivs lintian git ca-certificates
# The checkout belongs to another user, not to root.
git config --global --add safe.directory "$PWD"

version=$(ci/package-version.sh)
snapshot=$(ci/package-version.sh snapshot)
debversion="$version${snapshot:+~$snapshot}-1~$suffix"

workdir=$(mktemp -d)
src="$workdir/ups-gui-$version"
git archive --format=tar --prefix="ups-gui-$version/" HEAD | tar -x -C "$workdir"
cp -r "$src/packaging/debian" "$src/debian"
sed -i "1s/^ups-gui ([^)]*)/ups-gui ($debversion)/" "$src/debian/changelog"

cd "$src"
mk-build-deps --install --remove \
  --tool 'apt-get -y --no-install-recommends' debian/control
dpkg-buildpackage -b -us -uc
cd - >/dev/null

debs=("$workdir"/ups-gui*_"${debversion}"_*.deb)
for deb in "${debs[@]}"; do
  dpkg-deb --info "$deb"
  dpkg-deb --contents "$deb"
done
lintian --fail-on error --display-info "${debs[@]}"

mkdir -p dist
cp "${debs[@]}" dist/
