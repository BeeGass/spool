#!/usr/bin/env bash
# Makes everything that people download: archives for all systems, packages for Linux, installers for Windows.
#
#   packaging/build.sh <from> <to>
#
# <from> has the app in `app`, the licenses of others in `notices.txt`, and the compiled programs of each system
# in a folder of its own, such as `linux-x86_64`. Systems that are missing there are left out. It needs curl, jq,
# nfpm, GNU tar, unzip and zip. The release does this on a machine of GitHub, and it works the same anywhere else.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
from=$(cd "$1" && pwd)
mkdir -p "$2"
to=$(cd "$2" && pwd)
cd "$root"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
# Everything gets the time of the commit, so the same sources make the same files.
time=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}
export SOURCE_DATE_EPOCH=$time

# A folder with bin, lib and share, for Linux and macOS. $1: the system. $2: where it goes.
lay_out() {
  mkdir -p "$2"/{bin,lib/spool,share/doc/spool,share/licenses/spool,share/spool}
  install -m 755 "$from/$1"/spool* "$2/bin/"
  packaging/fetch.sh go2rtc "$1" "$2/lib/spool/go2rtc"
  cp -R "$from/app" "$2/share/spool/app"
  install -m 644 "$scratch/texts.json" "$2/share/spool/texts.json"
  install -m 644 packaging/README.txt "$2/share/doc/spool/README.txt"
  install -m 644 LICENSE "$from/notices.txt" "$2/share/licenses/spool/"
  tidy "$2"
}

# The programs may be started, and everything can be read by everybody.
tidy() { chmod -R u=rwX,go=rX "$1" && find "$1" -exec touch -h -d "@$time" {} +; }

# archive <folder>: a tar file that does not say who has made it.
archive() {
  tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$time" -C "$scratch" -cf - "$1" |
    gzip -9 --no-name >"$to/$1.tar.gz"
}

linux() {
  local name=spool-$version-linux-$1 tree=$scratch/package-$1
  lay_out "linux-$1" "$tree"
  cp -R "$tree" "$scratch/alpine-$1"
  # Alpine has no systemd, which the guard cannot do without.
  rm "$scratch/alpine-$1/bin/spool-guard"

  mkdir -p "$tree"/lib/{systemd/system,sysusers.d}
  install -m 644 packaging/linux/systemd/* "$tree/lib/systemd/system/"
  install -m 644 packaging/linux/sysusers.conf "$tree/lib/sysusers.d/spool.conf"
  tidy "$tree"

  # The same for /usr/local, with the settings as an example.
  cp -R "$tree" "$scratch/$name"
  sed -i.old 's#/usr/bin/spool#/usr/local/bin/spool#g' "$scratch/$name"/lib/systemd/system/*
  rm "$scratch/$name"/lib/systemd/system/*.old
  install -m 644 packaging/linux/spool.conf "$scratch/$name/share/spool/spool.conf"
  tidy "$scratch/$name"
  archive "$name"

  local kind
  for kind in deb rpm archlinux; do
    ARCH=$2 VERSION=$version TREE=$tree nfpm package --config packaging/linux/nfpm.yaml --packager $kind --target "$to"
  done
  ARCH=$2 VERSION=$version TREE=$scratch/alpine-$1 \
    nfpm package --config packaging/linux/nfpm.yaml --packager apk --target "$to"
}

macos() {
  local name=spool-$version-macos-$1
  lay_out "macos-$1" "$scratch/$name"
  archive "$name"
}

windows() {
  local name=spool-$version-windows-$1
  local tree=$scratch/$name
  mkdir -p "$tree/licenses"
  cp "$from/windows-$1/spool.exe" "$tree/"
  packaging/fetch.sh go2rtc "windows-$1" "$tree/go2rtc.exe"
  cp -R "$from/app" "$tree/app"
  cp "$scratch/texts.json" "$tree/"
  # The editor of older Windows versions wants its own ends of lines.
  sed 's/$/\r/' packaging/README.txt >"$tree/README.txt"
  cp LICENSE "$from/notices.txt" "$tree/licenses/"
  tidy "$tree"
  (cd "$scratch" && zip -q -9 -X -r "$to/$name.zip" "$name")
  ARCH=$2 VERSION=$version TREE=$tree \
    nfpm package --config packaging/windows/nfpm.yaml --packager msi --target "$to/$name.msi"
}

packaging/fetch.sh texts "$scratch/texts.json"

has() { [ -d "$from/$1" ]; }
if has linux-x86_64; then linux x86_64 amd64; fi
if has linux-aarch64; then linux aarch64 arm64; fi
if has macos-x86_64; then macos x86_64; fi
if has macos-aarch64; then macos aarch64; fi
if has windows-x86_64; then windows x86_64 amd64; fi
if has windows-aarch64; then windows aarch64 arm64; fi

cd "$to"
shasum -a 256 spool* | tee SHA256SUMS
