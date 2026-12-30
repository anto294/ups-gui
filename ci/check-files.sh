#!/usr/bin/env bash
# Checks what the compiler does not see, in a Debian 13 container: the scripts, the desktop entry,
# the AppStream data, the icon, the polkit action, the service for the sleep, the panel of Plasma and
# the manual pages.
set -euo pipefail

export DEBIAN_FRONTEND=noninteractive
apt-get -o Acquire::Retries=3 update
apt-get -o Acquire::Retries=3 install -y --no-install-recommends \
  shellcheck python3 desktop-file-utils appstream libxml2-utils mandoc systemd

shellcheck ci/*.sh scripts/*.sh
# Its values are put in by ups-gui.
shellcheck -e SC2154 core/src/upsmon-setup.sh
# What the packages run when they are installed. pacman calls the functions of its own.
shellcheck packaging/debian/ups-gui.postinst
shellcheck -s bash -e SC2329 packaging/aur/ups-gui.install
# The version is in each recipe of the packages too.
version=$(ci/package-version.sh)
grep -qx "pkgver=$version" packaging/aur/PKGBUILD
grep -q "> - $version-1\$" packaging/rpm/ups-gui.spec
grep -Eqx "Version: +$version%\{\?snapshot:~%\{snapshot\}\}" packaging/rpm/ups-gui.spec
python3 - scripts/*.py <<'PY'
import ast, sys
for path in sys.argv[1:]:
    ast.parse(open(path, encoding="utf-8").read(), path)
PY
# The service that has NUT sleep with the computer.
systemd-analyze verify --man=no packaging/linux/ups-gui-nut-sleep.service
# What Plasma reads of its panel.
python3 -m json.tool plasma/metadata.json >/dev/null

id=io.github.anto294.ups-gui
desktop-file-validate "packaging/linux/$id.desktop"
# No network: the address of a screenshot is of a file of this repository, checked below.
appstreamcli validate --no-net --explain "packaging/linux/$id.metainfo.xml"
xmllint --nonet --noout "packaging/linux/$id.svg" "packaging/linux/$id.policy"
mandoc -T lint -W warning packaging/linux/ups-gui.1

# The pictures the AppStream data and the README show are in the repository.
{ grep -oE 'main/img/[^<]+' "packaging/linux/$id.metainfo.xml" | sed 's|^main/||'
  grep -oE 'src="img/[^"]+' README.md | sed 's|^src="||'
} | while read -r picture; do
  test -s "$picture" || { echo "no such picture: $picture" >&2; exit 1; }
done
echo "files: ok"
