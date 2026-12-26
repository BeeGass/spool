#!/usr/bin/env bash
# Loads one of the parts that parts.json names, and lets nothing through but exactly the expected file.
#
#   packaging/fetch.sh texts <to>
#   packaging/fetch.sh go2rtc <system> <to>
#
# The system is linux-x86_64, linux-aarch64, macos-x86_64, macos-aarch64, windows-x86_64 or windows-aarch64.
set -euo pipefail

parts=$(dirname "${BASH_SOURCE[0]}")/parts.json
part() { jq --exit-status --raw-output "$1" "$parts" | tr -d '\r'; }
# The shell that comes with Git for Windows has the second one. It has no unzip either, but the tar of Windows
# itself reads such archives.
if command -v shasum >/dev/null; then sums=(shasum -a 256); else sums=(sha256sum); fi
unzip_to() {
  if command -v unzip >/dev/null; then
    unzip -q "$scratch/part" -d "$1"
  else
    "$(cygpath "$SYSTEMROOT")/System32/tar.exe" -xf "$scratch/part" -C "$1"
  fi
}
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# fetch <address> <sha256>
fetch() {
  curl --fail --silent --show-error --location --retry 3 --output "$scratch/part" "$1"
  (cd "$scratch" && echo "$2  part" | "${sums[@]}" --check --quiet)
}

case $1 in
  texts)
    fetch "$(part .texts.url)" "$(part .texts.sha256)"
    gunzip --stdout <"$scratch/part" >"$2"
    ;;
  go2rtc)
    case $2 in
      linux-x86_64) archive=go2rtc_linux_amd64.tar.gz ;;
      linux-aarch64) archive=go2rtc_linux_arm64.tar.gz ;;
      macos-x86_64) archive=go2rtc_darwin_amd64.tar.gz ;;
      macos-aarch64) archive=go2rtc_darwin_arm64.tar.gz ;;
      windows-x86_64) archive=go2rtc_win64.zip ;;
      windows-aarch64) archive=go2rtc_win_arm64.zip ;;
      *) echo "fetch.sh: there is no system $2" >&2 && exit 2 ;;
    esac
    fetch "$(part .go2rtc.from)/releases/download/v$(part .go2rtc.version)/$archive" "$(part ".go2rtc.sha256[\"$archive\"]")"
    # There is nothing in it but the program.
    mkdir "$scratch/inside"
    case $archive in
      *.zip) unzip_to "$scratch/inside" ;;
      *) tar -xzf - -C "$scratch/inside" <"$scratch/part" ;;
    esac
    install -m 755 "$scratch"/inside/* "$3"
    ;;
  *) echo "fetch.sh: there is no part $1" >&2 && exit 2 ;;
esac
