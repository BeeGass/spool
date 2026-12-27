#!/usr/bin/env bash
# Tries the installed package with a Wi-Fi of the printer's own, on simulated radios. The printer is the one made
# of software, in a network of its own, so it is as far away as a real one. In the end the package is removed, and
# nothing of it may be left.
#
# Only for a machine that nobody needs afterwards: it changes the network, and needs root. CI runs it on Ubuntu.
# It needs the packages hostapd, nftables, wpasupplicant, busybox, iw, curl and jq.
set -euo pipefail

readonly SERVER=10.77.0.1 PRINTER=10.77.0.2
readonly KEPT=/var/lib/spool-wifi

step() { printf '\n== %s\n' "$1"; }
fail() {
  echo "FAILED: $1" >&2
  exit 1
}
# Whatever it was that ended this, what the programs have written says more.
trap '[ $? -eq 0 ] || journalctl --no-pager --lines=60 --unit="spool*" >&2' EXIT
# until_it <seconds> <what> <command...>
until_it() {
  local seconds=$1 what=$2
  shift 2
  for ((second = 0; second < seconds; second++)); do
    if "$@" >/dev/null 2>&1; then return; fi
    sleep 1
  done
  fail "$what, after $seconds seconds"
}
in_printer() { ip netns exec printer "$@"; }
counted() {
  nft --json list counter inet spool_guard "$1" | jq '[.nftables[].counter // empty | .packets][0]'
}
is_talking() { [ -n "$(ss -Htn state established dst "$PRINTER:8883")" ]; }

step "Setting it up"
modprobe mac80211_hwsim radios=2
one=$(echo /sys/class/net/*/phy80211 | cut -d" " -f1)
radio=$(basename "$(dirname "$one")")
spool-guard setup --country US --radio "$radio"
cat /etc/spool/guard.conf

step "As after the next start of the computer"
# The radio gets its new name when it appears, so it has to go for that.
modprobe --remove mac80211_hwsim
udevadm control --reload
systemctl restart systemd-networkd.service
systemctl start spool-guard.service spool-guard-watch.service spool-guard-ask.path
modprobe mac80211_hwsim radios=2
until_it 60 "the Wi-Fi is not there" systemctl is-active spool-wifi.service
until_it 30 "the server has no address" sh -c "ip address show dev printer0 | grep -q $SERVER/30"

step "The console, and a printer that it knows"
install -d -o spool -g spool -m 700 /var/lib/spool
echo '{"serial":"20P9AA000000001","code":"12345678","address":null,"certificate":null,"finished":true}' \
  >/var/lib/spool/printer.json
chown spool:spool /var/lib/spool/printer.json
systemctl enable spool.service
systemctl restart spool.service
until_it 30 "the app does not answer" curl --fail --silent http://127.0.0.1:8092/health
systemctl show --property=ExecStart --value spool.service | grep -o 'spool --config[^;]*'

step "The printer joins its Wi-Fi with the password from the app"
for one in /sys/class/net/*/phy80211; do
  card=$(basename "$(dirname "$one")")
  if [ "$card" != printer0 ]; then break; fi
done
ip netns add printer
iw phy "$(cat "/sys/class/net/$card/phy80211/name")" set netns name printer
in_printer ip link set lo up
wpa_passphrase printer-only "$(runuser -u spool -- cat $KEPT/password)" >/tmp/printer.conf
in_printer wpa_supplicant -B -i "$card" -c /tmp/printer.conf -C /run/printer
in_printer ip link set "$card" up
# busybox only says what it was given. The printer behaves as if the server was its way to everywhere.
cat >/tmp/lease <<END
#!/bin/sh
[ "\$1" = bound ] || exit 0
env | grep -E '^(ip|router|dns|ntpsrv|serverid)=' >/tmp/given
ip address replace "\$ip/30" dev "\$interface"
ip route replace default via "\$serverid"
END
chmod +x /tmp/lease
until_it 60 "it gets no address" ip netns exec printer busybox udhcpc -i "$card" -fnq -t 3 -T 2 -s /tmp/lease
cat /tmp/given
grep -q "^ip=$PRINTER$" /tmp/given || fail "this is another address"
if grep -qE '^(router|dns|ntpsrv)=' /tmp/given; then fail "it was told a way out"; fi

step "The console talks to it"
systemd-run --quiet --unit=pretend --property=NetworkNamespacePath=/run/netns/printer \
  /usr/bin/spool pretend --listen "$PRINTER" --commands-port 8883 --files-port 990 --camera-port 322
until_it 60 "the console does not find the printer" is_talking

step "The printer tries to get out"
router=$(ip route show default | sed -n 's/.* via \([^ ]*\).*/\1/p' | head -1)
own=$(ip route get "$router" | sed -n 's/.* src \([^ ]*\).*/\1/p' | head -1)
before=$(counted tried_internet)
for target in "1.1.1.1 443" "$router 80" "$own 22" "$SERVER 22" "$SERVER 8092"; do
  read -r address port <<<"$target"
  if in_printer busybox nc -w 2 "$address" "$port" </dev/null >/dev/null 2>&1; then
    fail "it reached $address, port $port"
  fi
  echo "stopped: $address, port $port"
done
[ "$(counted tried_internet)" -gt "$before" ] || fail "nobody has counted that"
[ "$(counted tried_home)" -gt 0 ] || fail "nobody has counted the tries at home"
[ "$(counted got_past)" -eq 0 ] || fail "something got past the first wall"
until_it 30 "the watcher does not say so" jq --exit-status '.counters.internet > 0 and .joined and .off == null' /run/spool-guard/now.json
jq --compact-output '{counters, joined, tries: [.tries[] | {to, port, kind}]}' /run/spool-guard/now.json

step "Nobody else on this computer talks to the printer"
if busybox nc -w 2 "$PRINTER" 8883 </dev/null >/dev/null 2>&1; then fail "root got through"; fi
if runuser -u nobody -- busybox nc -w 2 "$PRINTER" 8883 </dev/null >/dev/null 2>&1; then fail "nobody got through"; fi

step "And the console reaches nothing else"
if runuser -u spool -- busybox nc -w 2 "$router" 53 </dev/null >/dev/null 2>&1; then fail "it reached the router"; fi
[ "$(counted service_out)" -gt 0 ] || fail "nobody has counted that"

step "A hole in the first wall switches the Wi-Fi off"
# All the rules are still there, so what gets through is the only thing that gives it away.
nft insert rule inet spool_guard first_wall accept
# What the console has just tried ends the watcher, and the Wi-Fi with it until both are back. So the printer
# tries again and again.
gets_past() {
  in_printer busybox nc -w 1 1.1.1.1 443 </dev/null
  [ -s $KEPT/off ]
}
until_it 60 "nobody has raised the alarm" gets_past
until_it 20 "the Wi-Fi is still on" sh -c "! systemctl is-active --quiet spool-wifi.service"
jq . $KEPT/off
[ "$(jq .packets $KEPT/off)" -gt 0 ] || fail "the alarm has another reason"

step "Removing it takes everything back except the rules, which stay until the next start"
apt-get purge -q -y spool
left=$(find /etc /usr/bin /usr/lib/systemd /var/lib -path /var/lib/docker -prune -o \( -name "spool*" -o -name "*-spool*" \) -print)
[ -z "$left" ] || fail "this is still there: $left"
nft list table inet spool_guard >/dev/null || fail "the printer is without rules before the radio is gone"

step "All of it works."
