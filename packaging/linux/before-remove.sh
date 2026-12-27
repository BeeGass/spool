#!/bin/sh
# Runs before SPOOL is removed. dpkg and rpm also run it before an update, which leaves everything running.
set -e

case "${1:-}" in
  1 | upgrade | deconfigure | failed-upgrade) exit 0 ;;
esac
[ -d /run/systemd/system ] || exit 0

systemctl disable --now spool.service
if [ -e /etc/spool/guard.conf ]; then
  spool-guard remove
fi
