#!/bin/sh
# Installs the package in a fresh container, opens the app there with the printer made of software, and removes
# the package again.
# Usage: docker run --rm --volume <dist>:/dist:ro --volume <this folder>:/try:ro <image> sh /try/try-package.sh
set -eu

machine=$(uname -m)
# shellcheck disable=SC1091 # every system has its own
system=$(. /etc/os-release && echo "$ID")
echo "== $system on $machine"
case $system in
  debian | ubuntu)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q
    apt-get install -q -y --no-install-recommends curl "/dist/$(cd /dist && echo spool_*_"$(dpkg --print-architecture)".deb)"
    ;;
  fedora | rocky | almalinux)
    # Rocky and Alma have a smaller curl, which must not be replaced.
    command -v curl >/dev/null || dnf install -y curl
    dnf install -y --nogpgcheck --setopt=install_weak_deps=False /dist/spool-*."$machine".rpm
    ;;
  opensuse*)
    zypper --non-interactive install --no-recommends --allow-unsigned-rpm curl /dist/spool-*."$machine".rpm
    ;;
  arch)
    pacman -Syu --noconfirm curl
    pacman -U --noconfirm /dist/spool-*-"$machine".pkg.tar.zst
    ;;
  alpine) apk add --no-cache --allow-untrusted curl /dist/spool_*_"$machine".apk ;;
  *) echo "nobody has thought of $system yet" >&2 && exit 1 ;;
esac

id spool
spool --version
spool try --port 18092 &
seconds=0
until curl --fail --silent http://127.0.0.1:18092/health; do
  seconds=$((seconds + 1))
  [ $seconds -lt 30 ] || exit 1
  sleep 1
done
curl --fail --silent http://127.0.0.1:18092/ | grep '<title>'
kill $!

case $system in
  debian | ubuntu) apt-get remove -q -y spool ;;
  fedora | rocky | almalinux) dnf remove -y spool ;;
  opensuse*) zypper --non-interactive remove spool ;;
  arch) pacman -R --noconfirm spool ;;
  alpine) apk del spool ;;
esac
[ ! -e /usr/bin/spool ] || { echo "the program is still there" >&2 && exit 1; }
echo "== It works on $system"
