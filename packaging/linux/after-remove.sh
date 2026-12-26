#!/bin/sh
# Runs after SPOOL was removed. Only dpkg has a word for "and forget everything".
set -e

if [ "${1:-}" = purge ]; then
  rm -rf /var/lib/spool /var/lib/spool-wifi /etc/spool
fi
if [ -d /run/systemd/system ]; then
  systemctl daemon-reload
fi
