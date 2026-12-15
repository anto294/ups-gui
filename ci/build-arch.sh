#!/usr/bin/env bash
# Builds the Arch Linux packages inside an Arch container, from the repository mounted as the
# working directory, and writes them to dist/.
#
#   ci/build-arch.sh            the current commit
#   ci/build-arch.sh release    the tagged version from GitHub; its PKGBUILD, with the checksum
#                               filled in, and its .SRCINFO go to dist/ too, for the AUR
set -euo pipefail

mode="${1:-}"

pacman -Syu --noconfirm --needed base-devel git namcap
# The checkout belongs to another user, not to root.
git config --global --add safe.directory "$PWD"
version=$(ci/package-version.sh)

# makepkg refuses to run as root.
id builder >/dev/null 2>&1 || useradd -m builder
work=$(mktemp -d)
cp packaging/aur/PKGBUILD "$work/"
if [ "$mode" = release ]; then
  curl -fsSL -o "$work/ups-gui-$version.tar.gz" \
    "https://github.com/anto294/ups-gui/archive/v$version.tar.gz"
  sum=$(sha256sum "$work/ups-gui-$version.tar.gz" | cut -d' ' -f1)
  sed -i "s/^sha256sums=.*/sha256sums=('$sum')/" "$work/PKGBUILD"
else
  # The source makepkg would download, made from this commit instead. A commit that is no
  # release comes before the release it leads to: 0.1.0 is newer than 0.1.0alpha.git…
  snapshot=$(ci/package-version.sh snapshot)
  pkgver="$version${snapshot:+alpha.$snapshot}"
  sed -i "s/^pkgver=.*/pkgver=$pkgver/" "$work/PKGBUILD"
  git archive --format=tar.gz --prefix="ups-gui-$pkgver/" -o "$work/ups-gui-$pkgver.tar.gz" HEAD
fi
chown -R builder "$work"

# makepkg installs what the PKGBUILD needs through sudo.
echo 'builder ALL=(ALL) NOPASSWD: /usr/bin/pacman' > /etc/sudoers.d/builder
cd "$work"
sudo -u builder makepkg --syncdeps --noconfirm
# The script runs as root: the file is meant to be written by it.
# shellcheck disable=SC2024
sudo -u builder makepkg --printsrcinfo > .SRCINFO
namcap PKGBUILD
for pkg in *.pkg.tar.zst; do
  pacman -Qip "$pkg"
  pacman -Qlp "$pkg"
  namcap "$pkg"
done
cd - >/dev/null

mkdir -p dist
cp "$work"/*.pkg.tar.zst dist/
if [ "$mode" = release ]; then
  cp "$work/PKGBUILD" dist/PKGBUILD
  cp "$work/.SRCINFO" dist/SRCINFO
fi
