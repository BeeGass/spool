#!/bin/sh
# Runs after SPOOL was installed, and after each update.
set -e

if command -v systemd-sysusers >/dev/null; then
  systemd-sysusers spool.conf
elif ! getent passwd spool >/dev/null; then
  useradd --system --user-group --home-dir /var/lib/spool --shell /usr/sbin/nologin spool
fi

# A container has no systemd that runs.
[ -d /run/systemd/system ] || exit 0

systemctl daemon-reload
# Whatever runs goes on with the new programs. The rules are loaded in place, after a look at what the old
# ones have counted, so there is never a moment without any.
if systemctl is-active --quiet spool-guard.service; then
  systemctl reload spool-guard.service
  systemctl try-restart spool-guard-watch.service
fi
systemctl try-restart spool.service
