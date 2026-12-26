#!/usr/bin/env bash
# Prints the formula for Homebrew that belongs to a release.
#
#   packaging/macos/formula.sh <folder> [address]
#
# <folder> has the archives of packaging/build.sh and their SHA256SUMS. The address is where they can be loaded
# from, if that is not the release itself.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)
from=${2:-https://github.com/BeeGass/spool/releases/download/v$version}

sum() { awk -v name="spool-$version-$1.tar.gz" '$2 == name { print $1; found = 1 } END { exit !found }' "$sums"; }
sums=$1/SHA256SUMS

sed -e '1d' -e "s#FROM#$from#; s#VERSION#$version#" \
  -e "s#SHA_MACOS_AARCH64#$(sum macos-aarch64)#; s#SHA_MACOS_X86_64#$(sum macos-x86_64)#" \
  -e "s#SHA_LINUX_AARCH64#$(sum linux-aarch64)#; s#SHA_LINUX_X86_64#$(sum linux-x86_64)#" \
  "$root/packaging/macos/spool.rb"
