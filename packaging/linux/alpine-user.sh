#!/bin/sh
# Runs before SPOOL is installed on Alpine.
addgroup -S spool 2>/dev/null
adduser -S -D -H -h /var/lib/spool -s /sbin/nologin -G spool -g "Console of the 3D printer" spool 2>/dev/null
exit 0
