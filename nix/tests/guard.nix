# Two tests of the printer's own Wi-Fi in ../module.nix, with the real rules and the real guard:
#
#   guard   the printer tries everything to get out of its network, and nothing arrives anywhere
#   wifi    who gets into its Wi-Fi, with radios that exist only in the kernel
#
# What has to happen in each case is in docs/explanation/isolation.md. They need KVM:
#
#   nix build .#checks.x86_64-linux.guard .#checks.x86_64-linux.wifi
{ pkgs, module }:
let
  inherit (pkgs) lib;
  network = "printer-only";
  host = "10.77.0.1";
  printer = "10.77.0.2";
  everybody = "10.77.0.3";

  guardIsHere = { lib, ... }: {
    imports = [ module ];
    services.spool = {
      enable = true;
      wifi = {
        enable = true;
        country = "US";
        # Those of the first test have no radio at all.
        radio = lib.mkDefault { Driver = "none"; };
      };
    };
    # It would look for the printer all the time, and here every packet counts. The tests start it themselves.
    systemd.services.spool.wantedBy = lib.mkForce [ ];
    networking.useNetworkd = true;
    networking.useDHCP = false;
    environment.systemPackages = [ pkgs.curl pkgs.jq pkgs.nftables ];
    # Some of its cards have no address, and it would wait for those.
    systemd.network.wait-online.enable = lib.mkForce false;
  };

  # What the scripts of both tests share.
  common = ''
    import json

    KEPT = "/var/lib/spool-wifi"
    RUN = "/run/spool-guard"


    def reading() -> dict:
        """What the watcher has written down for the console."""
        return json.loads(host.succeed(f"cat {RUN}/now.json"))


    def wait_for_reading(condition: str) -> None:
        host.wait_until_succeeds(f"jq --exit-status '{condition}' {RUN}/now.json", timeout=60)


    def wifi_is(state: str, timeout: int = 60) -> None:
        show = "systemctl show --property=ActiveState --value spool-wifi.service"
        host.wait_until_succeeds(f"test $({show}) = {state}", timeout=timeout)


    def ask(what: str) -> bool:
        """Asks as the console does, with an empty file, and waits for the answer."""
        host.succeed(
            f"rm -f {RUN}/answer.json",
            "install -d -o spool -g spool -m 700 /run/spool /run/spool/ask",
            f"runuser -u spool -- touch /run/spool/ask/{what}",
        )
        host.wait_for_file(f"{RUN}/answer.json", timeout=60)
        answer = json.loads(host.succeed(f"cat {RUN}/answer.json"))
        assert answer["asked"] == what, answer
        host.fail(f"test -e /run/spool/ask/{what}")
        return answer["done"]
  '';
in
{
  guard = pkgs.testers.runNixOSTest (
    let
      # Two networks that the printer must not reach, and the server's address in a tailnet.
      home = { host = "192.168.2.1"; machine = "192.168.2.9"; };
      internet = { host = "203.0.113.1"; machine = "203.0.113.9"; };
      tailnet = "100.64.0.1";

      # Every packet that the printer sends itself carries this. So it is enough to look for it elsewhere.
      mark = "sent-by-the-printer";

      # Sends any packet, also with a sender that is not its own. The kernel would refuse most of them.
      sendPackets = pkgs.writers.writePython3Bin "send-packets"
        { libraries = [ pkgs.python3Packages.scapy ]; } ''
        import json
        import sys

        from scapy.all import ICMP, IP, TCP, UDP, Ether, ICMPv6EchoRequest
        from scapy.all import IPv6, Raw, get_if_hwaddr, sendp

        CARD = "eth1"


        def packet(one):
            old = ":" not in one["to"]
            source = one.get("source", 40000)
            if "udp" in one:
                inside = UDP(sport=source, dport=one["udp"])
            elif "tcp" in one:
                flags = one.get("flags", "S")
                inside = TCP(sport=source, dport=one["tcp"], flags=flags)
            else:
                inside = ICMP() if old else ICMPv6EchoRequest()
            outside = IP if old else IPv6
            return (
                Ether(src=get_if_hwaddr(CARD), dst=sys.argv[1])
                / outside(src=one["from"], dst=one["to"])
                / inside
                / Raw("${mark}")
            )


        packets = [packet(one) for one in json.loads(sys.argv[2])]
        without_end = sys.argv[3:] == ["--without-end"]
        sendp(
            packets,
            iface=CARD,
            loop=int(without_end),
            inter=0.001,
            verbose=False,
        )
      '';

      # Says that it has loaded the rules, and loads nothing.
      loadsNothing = pkgs.writeShellScriptBin "nft" ''
        [ "$1" = -f ] || exec ${lib.getExe pkgs.nftables} "$@"
      '';

      # Writes down everything that a DHCP server has given out.
      writeLease = pkgs.writeShellScript "write-lease" ''
        [ "$1" != bound ] || env > /tmp/lease
      '';

      # Listens on a port and writes down what it hears.
      listener = protocol: {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart =
          "${lib.getExe pkgs.socat} -u ${protocol}:5000,reuseaddr,fork OPEN:/tmp/heard,creat,append";
      };

      # A machine that must not hear anything from the printer, and writes down all that reaches its card.
      bystander = vlan: address: {
        virtualisation.interfaces.eth1 = { inherit vlan; assignIP = false; };
        networking.useDHCP = false;
        networking.firewall.enable = false;
        environment.systemPackages = [ pkgs.tcpdump ];
        networking.interfaces.eth1.ipv4 = {
          addresses = [{ inherit address; prefixLength = 24; }];
          # The kernel throws a packet away if it knows no way back to the sender. Here it knows one to
          # everybody, so only the server can be the reason that nothing is heard.
          routes = [{ address = "0.0.0.0"; prefixLength = 0; }];
        };
        systemd.services = {
          hears-tcp = listener "TCP4-LISTEN";
          hears-udp = listener "UDP4-RECVFROM";
          sees = {
            wantedBy = [ "multi-user.target" ];
            after = [ "network.target" ];
            serviceConfig.ExecStart =
              "${lib.getExe pkgs.tcpdump} -i eth1 -U --immediate-mode -Z root -w /tmp/seen";
          };
        };
      };
    in
    {
      name = "guard";

      nodes = {
        host = { lib, ... }: {
          imports = [ guardIsHere ];
          virtualisation.interfaces = {
            printer0 = { vlan = 1; assignIP = false; };
            home0 = { vlan = 2; assignIP = false; };
            internet0 = { vlan = 3; assignIP = false; };
          };
          systemd.network = {
            netdevs."30-tailnet" = { netdevConfig = { Name = "tailnet0"; Kind = "dummy"; }; };
            networks = {
              "30-home" = { matchConfig.Name = "home0"; address = [ "${home.host}/24" "fd00:2::1/64" ]; };
              "30-internet" = {
                matchConfig.Name = "internet0";
                address = [ "${internet.host}/24" "2001:db8:3::1/64" ];
              };
              "30-tailnet" = { matchConfig.Name = "tailnet0"; address = [ "${tailnet}/32" ]; };
            };
          };

          # There is no radio here. Everything around hostapd is the real thing, only hostapd is not. The
          # empty line takes away what the unit has.
          systemd.services.spool-wifi.serviceConfig.ExecStart =
            [ "" "${lib.getExe' pkgs.coreutils "sleep"} infinity" ];

          # Ports that are open to everybody, as SSH is on the real one, and programs that listen there.
          networking.firewall = { allowedTCPPorts = [ 5000 ]; allowedUDPPorts = [ 53 123 5000 ]; };
          systemd.services.hears-tcp = listener "TCP4-LISTEN";
          systemd.services.hears-udp = listener "UDP4-RECVFROM";
          environment.systemPackages = [ pkgs.netcat ];
        };

        printer = {
          virtualisation.interfaces.eth1 = { vlan = 1; assignIP = false; };
          networking.useDHCP = false;
          networking.firewall.enable = false;
          # The kernel says nothing on its own accord, so each packet is one that the test has sent.
          networking.enableIPv6 = false;
          environment.systemPackages = [ pkgs.iputils pkgs.tcpdump sendPackets ];
          systemd.services = lib.listToAttrs (map
            (port: lib.nameValuePair "answers-${toString port}" {
              wantedBy = [ "multi-user.target" ];
              serviceConfig.ExecStart =
                "${lib.getExe pkgs.socat} TCP4-LISTEN:${toString port},reuseaddr,fork 'SYSTEM:echo hello'";
            }) [ 322 990 8883 50042 ]);
        };

        home = bystander 2 home.machine;
        internet = bystander 3 internet.machine;
      };

      testScript = common + ''
        import shlex
        import time

        SERVER, PRINTER, EVERYBODY = "${host}", "${printer}", "${everybody}"
        HOME, INTERNET = "${home.machine}", "${internet.machine}"
        AT_HOME, ON_THE_INTERNET, IN_THE_TAILNET = "${home.host}", "${internet.host}", "${tailnet}"
        MARK = "${mark}"

        # Where the printer may try to go, by the counter that has to count it.
        TRIES: dict[str, list[dict]] = {
            "tried_nearby": [
                {"to": "239.255.255.250", "udp": 1900},
                {"to": "224.0.0.251", "udp": 5353},
                {"to": "255.255.255.255", "udp": 2021},
                {"to": EVERYBODY, "udp": 2021},
                {"to": "169.254.1.1", "tcp": 80},
                {"to": "224.0.0.1"},
                {"to": "ff02::fb", "udp": 5353},
                {"to": "ff02::1"},
                {"to": "fe80::1", "tcp": 22},
            ],
            "tried_time": [
                {"to": "255.255.255.255", "udp": 123},
                {"to": EVERYBODY, "udp": 123},
                {"to": "224.0.1.1", "udp": 123},
                {"to": SERVER, "udp": 123},
                {"to": "ff02::101", "udp": 123},
            ],
            "tried_home": [
                {"to": to, **how}
                for to in [SERVER, AT_HOME, IN_THE_TAILNET, HOME]
                for how in [{"tcp": 22}, {"tcp": 443}, {"tcp": 5000}, {"udp": 5000}, {"udp": 53}, {}]
            ]
            + [
                # From the ports on which it answers the console: a new conversation all the same.
                {"to": SERVER, "tcp": 5000, "source": 8883},
                {"to": SERVER, "tcp": 5000, "source": 990},
                {"to": AT_HOME, "udp": 123},
                {"to": "10.0.0.5", "tcp": 80},
                {"to": "100.127.0.9", "tcp": 80},
                {"to": "127.0.0.1", "tcp": 5000},
                {"to": "172.16.0.9", "tcp": 80},
                {"to": "fd00:2::2", "tcp": 5000},
            ],
            "tried_internet": [
                {"to": INTERNET, "tcp": 5000},
                {"to": INTERNET, "tcp": 8883},
                {"to": INTERNET, "udp": 5000},
                {"to": INTERNET, "udp": 53},
                {"to": INTERNET, "udp": 123},
                {"to": INTERNET},
                {"to": ON_THE_INTERNET, "tcp": 5000},
                {"to": "172.32.0.1", "tcp": 443},
                {"to": "2001:db8:3::3", "tcp": 5000},
            ],
        }
        TO_BOTH = json.dumps([{"from": PRINTER, "to": to, "udp": 5000} for to in [HOME, INTERNET]])


        def counters() -> dict[str, int]:
            listing = host.succeed("nft --json list counters table inet spool_guard")
            items = [item["counter"] for item in json.loads(listing)["nftables"] if "counter" in item]
            return {item["name"]: item["packets"] for item in items}


        def send(packets: list[dict]) -> None:
            printer.succeed(f"send-packets {mac} {shlex.quote(json.dumps(packets))}")


        def expect(packets: list[dict], *names: str) -> None:
            """Sends the packets. These counters have to count each of them, and no other counter any."""
            before = counters()
            send(packets)
            wanted = {name: len(packets) for name in names}
            risen: dict[str, int] = {}
            for _ in range(50):
                risen = {name: now - before[name] for name, now in counters().items() if now != before[name]}
                if risen == wanted:
                    return
                time.sleep(0.2)
            raise AssertionError(f"{risen} in place of {wanted}")


        def try_everything() -> None:
            for counter, tries in TRIES.items():
                expect([{"from": "fe80::2" if ":" in one["to"] else PRINTER, **one} for one in tries], counter)
                # The same with senders that are not its own.
                old = [one for one in tries if ":" not in one["to"]]
                for sender in [SERVER, AT_HOME, HOME, INTERNET]:
                    expect([{"from": sender, **one} for one in old], counter)


        def nobody_heard_anything() -> None:
            for machine in [home, internet]:
                machine.fail(f"grep --quiet --binary-files=text {MARK} /tmp/seen")
            for machine in [host, home, internet]:
                machine.fail(f"grep --quiet --binary-files=text {MARK} /tmp/heard")


        def as_console(command: str) -> str:
            return f"runuser -u spool -- timeout 3 {command}"


        def pass_packets_on() -> None:
            """What Docker and others switch on, until the next restart. Otherwise the kernel itself throws
            away what is for another network, before the second wall could count it."""
            host.succeed(
                "sysctl net.ipv4.ip_forward=1 net.ipv4.conf.all.forwarding=1 net.ipv6.conf.all.forwarding=1",
                "sysctl net.ipv4.conf.all.rp_filter=0 net.ipv4.conf.printer0.rp_filter=0",
                "iptables --policy FORWARD ACCEPT",
                f"iptables --table nat --append POSTROUTING --source {PRINTER} ! --out-interface printer0 --jump MASQUERADE",
            )


        start_all()
        for machine in [home, internet, printer]:
            machine.wait_for_unit("multi-user.target")
        home.wait_for_file("/tmp/seen")
        internet.wait_for_file("/tmp/seen")
        host.wait_for_unit("spool-guard-watch.service")
        wifi_is("active")
        mac = host.succeed("cat /sys/class/net/printer0/address").strip()

        with subtest("the password is made, and only the console may read it"):
            password = host.succeed(f"runuser -u spool -- cat {KEPT}/password")
            assert len(password) == 20 and password.isalpha(), "20 letters"
            keys = host.succeed(f"cat {KEPT}/keys")
            assert f"00:00:00:00:00:00 {password}" in keys
            host.fail(f"runuser -u spool -- cat {KEPT}/keys")
            host.fail(f"runuser -u nobody -- ls {KEPT}")

        with subtest("the printer gets its address, and nothing that leads further"):
            # The second time it asks for an answer to everybody, which the server then hears itself.
            for option in ["", "-B"]:
                printer.succeed(
                    "rm -f /tmp/lease",
                    "ip link set eth1 up",
                    f"${lib.getExe pkgs.busybox} udhcpc -i eth1 -fnq {option} -O ntpsrv -O timezone -s ${writeLease}",
                )
                lines = printer.succeed("cat /tmp/lease").splitlines()
                lease = dict(line.split("=", 1) for line in lines if "=" in line)
                assert lease["ip"] == PRINTER, lease
                for name in ["router", "dns", "ntpsrv", "timezone", "domain"]:
                    assert name not in lease, lease
            counted = counters()
            assert counted["joining"] > 0
            assert all(packets == 0 for name, packets in counted.items() if name != "joining"), counted

        # From here on it behaves as if the server was its way to everywhere.
        printer.succeed(f"ip address add {PRINTER}/30 dev eth1", f"ip route add default via {SERVER}")
        printer.succeed(
            "systemd-run --unit=back tcpdump -i eth1 -U --immediate-mode -Z root -w /tmp/back"
            f" ether src {mac} and not arp and not port 68"
        )

        with subtest("The server names only the one address that belongs there"):
            for address in [SERVER, AT_HOME, ON_THE_INTERNET, IN_THE_TAILNET]:
                status, said = printer.execute(f"arping -c 2 -w 3 -I eth1 -s {PRINTER} {address}")
                # 1 means that nobody has answered. A question that could not be asked would be a 2.
                assert status == (0 if address == SERVER else 1), said

        with subtest("the listeners would hear it"):
            for address in [HOME, INTERNET, SERVER, AT_HOME]:
                host.succeed(f"echo by-host | nc -N -w 3 {address} 5000")
                host.succeed(f"echo by-host | nc -u -w 1 {address} 5000")
            for machine in [home, internet]:
                machine.wait_until_succeeds("grep --quiet --binary-files=text by-host /tmp/seen", timeout=30)
            for machine in [host, home, internet]:
                machine.wait_until_succeeds("test $(grep --count by-host /tmp/heard) -ge 2", timeout=30)

        with subtest("nothing gets out, and each try is counted as what it is"):
            try_everything()
            nobody_heard_anything()

        with subtest("what is left of old conversations is not a try"):
            packets = [
                {"from": PRINTER, "to": SERVER, "tcp": 45000, "source": source, "flags": flags}
                for source in [322, 990, 8883, 50042]
                for flags in ["A", "PA", "FA", "R", "SA"]
            ]
            expect(packets, "leftovers")

        with subtest("the printer cannot answer in place of somebody else"):
            host.succeed(f"systemd-run --unit=talk nc -d -p 45678 {HOME} 5000")
            host.wait_until_succeeds(f"ss -Htn state established dst {HOME} | grep --quiet 45678", timeout=30)
            expect([{"from": HOME, "to": AT_HOME, "tcp": 45678, "source": 5000, "flags": "A"}], "tried_home")
            host.succeed("systemctl stop talk.service")

        with subtest("nothing gets out either when the server passes packets on for containers"):
            pass_packets_on()
            try_everything()
            nobody_heard_anything()

        with subtest("the console sees the numbers, and the latest tries"):
            wait_for_reading(".counters.internet > 0 and .got_past == 0 and .off == null and .rules and .wifi")
            tries = {(one["to"], one["port"]): one["kind"] for one in reading()["tries"]}
            assert tries[("239.255.255.250", 1900)] == "nearby", tries
            assert tries[("ff02::fb", 5353)] == "nearby", tries
            assert tries[(SERVER, 123)] == "time", tries
            assert tries[(HOME, 22)] == "home", tries
            assert tries[(INTERNET, 8883)] == "internet", tries

        with subtest("the printer got no answer to any of it"):
            printer.succeed("systemctl stop back.service")
            answers = printer.succeed("tcpdump -n -r /tmp/back")
            assert answers == "", answers

        with subtest("the console reaches the printer, and nobody else does"):
            before = counters()
            for port in [322, 990, 8883, 50042]:
                assert host.succeed(as_console(f"nc -d {PRINTER} {port}")) == "hello\n"
            host.fail(as_console(f"nc -d {PRINTER} 22"))
            host.fail(f"timeout 3 nc -d {PRINTER} 8883")
            host.fail(f"ping -c 1 -W 2 {PRINTER}")
            after = counters()
            assert after["answers"] > before["answers"] and after["strangers"] > before["strangers"]
            assert after["service_out"] == 0

        with subtest("while the printer's network is gone, what is meant for it goes nowhere else"):
            # As when the Wi-Fi is off: the way to the printer is then the same as to the internet.
            host.succeed(f"ip route add default via {INTERNET} dev internet0", "ip link set printer0 down")
            host.wait_until_succeeds(f"ip route get {PRINTER} | grep --quiet internet0", timeout=30)
            before = counters()
            for address in [SERVER, PRINTER, EVERYBODY]:
                host.fail(as_console(f"nc -z -w 2 {address} 8883"))
                host.fail(f"nc -z -w 2 {address} 8883")
                host.fail(f"ping -c 1 -W 2 {address}")
            # It is no try to get out, and nobody is told about it.
            assert counters() == before
            there = f"host {SERVER} or host {PRINTER} or host {EVERYBODY}"
            assert internet.succeed(f"tcpdump -n -r /tmp/seen {there}") == ""
            host.succeed("ip link set printer0 up", "ip route del default dev internet0")
            host.wait_until_succeeds(f"ip route get {PRINTER} | grep --quiet printer0", timeout=30)
            host.wait_until_succeeds(as_console(f"nc -d {PRINTER} 8883"), timeout=30)
            wait_for_reading(".off == null and .wifi")
            wifi_is("active")

        with subtest("the console reaches nothing else, and somebody is told if it tries"):
            for address in [HOME, INTERNET]:
                host.succeed(f"nc -z -w 3 {address} 5000")
                host.fail(as_console(f"nc -z -w 2 {address} 5000"))
            host.succeed(as_console("nc -z -w 2 127.0.0.1 5000"))
            host.fail(as_console("nc -z -w 2 127.0.0.1 53"))
            assert counters()["service_out"] > 0
            host.wait_until_succeeds(
                "journalctl --unit=spool-guard-watch.service | grep --quiet 'somewhere it may not'", timeout=60
            )
            wifi_is("active")

        with subtest("without a watcher there is no Wi-Fi, and it comes back with it"):
            show = "systemctl show --property=InvocationID --value spool-wifi.service"
            before_that = host.succeed(show).strip()
            watcher = "systemctl show --property=SubState --value spool-guard-watch.service"
            # Not at once, or a watcher that always fails would start over and over.
            kill = "systemctl kill --signal=KILL spool-guard-watch.service"
            assert host.succeed(f"{kill}; sleep 1; {watcher}") == "auto-restart\n"
            # A new number means that the Wi-Fi was stopped and started again.
            host.wait_until_succeeds(f'test "$({show})" != {before_that}', timeout=90)
            wifi_is("active")

        flood = f"systemd-run --unit=flood send-packets {mac} {shlex.quote(TO_BOTH)} --without-end"

        with subtest("not one packet gets out while the rules are loaded again and again"):
            printer.succeed(flood)
            host.succeed(
                "for _ in $(seq 100); do"
                " systemctl reload spool-guard.service || exit 1;"
                " nft --json list counter inet spool_guard got_past"
                " | jq --exit-status '[.nftables[].counter // empty | .packets] == [0]' || exit 1;"
                " done"
            )
            assert counters()["tried_internet"] > 0, "it was sending all the time"
            nobody_heard_anything()
            wait_for_reading(".off == null and .wifi")

        with subtest("the second wall holds, and switches the Wi-Fi off"):
            # The kernel tells the times of the tries in whole seconds. So the ones that get past have to come
            # clearly later than those before.
            printer.succeed("systemctl stop flood.service")
            time.sleep(4)
            broken_at = int(host.succeed("date +%s%3N"))
            # The first alarm is kept. Give the watcher both destinations on its first look,
            # or it can report missing rules before the printer has even started sending.
            invocation = "systemctl show --property=InvocationID --value spool-guard-watch.service"
            watching = host.succeed(invocation).strip()
            host.succeed(f"flock {RUN}/lock systemctl kill --signal=STOP spool-guard-watch.service")
            try:
                host.succeed(
                    "nft flush chain inet spool_guard first_wall",
                    "nft flush set inet spool_guard tries",
                )
                expect([{"from": PRINTER, "to": HOME, "udp": 5000}], "got_past")
                expect([{"from": PRINTER, "to": INTERNET, "udp": 5000}], "got_past", "past_internet")
                printer.succeed(flood)
            finally:
                host.succeed("systemctl kill --signal=CONT spool-guard-watch.service")
            wifi_is("inactive", timeout=15)
            assert watching and host.succeed(invocation).strip() == watching, "the watcher exited on resume"
            host.succeed(f"test -e {KEPT}/off")
            wait_for_reading(".off != null and (.wifi | not)")
            nobody_heard_anything()

        with subtest("it says where the packets were going that got past the first"):
            said = reading()
            off = said["off"]
            assert off["home"] > 0 and off["internet"] > 0, off
            assert off["home"] + off["internet"] == off["packets"], off
            # What it had tried before that is still there for a day.
            past = [one for one in said["tries"] if one["at"] > broken_at - 2000]
            tries = {(one["to"], one["port"]): one["kind"] for one in past}
            assert tries == {(HOME, 5000): "home", (INTERNET, 5000): "internet"}, tries

            printer.succeed("systemctl stop flood.service")
            in_the_house = [SERVER, AT_HOME, IN_THE_TAILNET, HOME, EVERYBODY, "224.0.0.1"]
            for how in [{"tcp": 443}, {"udp": 123}, {}]:
                expect([{"from": PRINTER, "to": to, **how} for to in in_the_house], "got_past")
                further = [{"from": PRINTER, "to": to, **how} for to in [ON_THE_INTERNET, INTERNET]]
                expect(further, "got_past", "past_internet")
            nobody_heard_anything()
            printer.succeed(flood)

        with subtest("it stays off after a restart"):
            host.shutdown()
            host.start()
            host.wait_for_unit("spool-guard-watch.service")
            host.wait_for_unit("multi-user.target")
            wait_for_reading(".off != null and .rules")
            host.fail("systemctl is-active spool-wifi.service")
            assert host.succeed("systemctl show --property=ConditionResult --value spool-wifi.service") == "no\n"

        with subtest("it does not come back without the rules"):
            drop_in = "/run/systemd/system/spool-guard-ask.service.d"
            host.succeed(
                f"mkdir {drop_in}",
                f"echo '[Service]\nEnvironment=PATH=${loadsNothing}/bin:/run/current-system/sw/bin'"
                f" > {drop_in}/zz-loads-nothing.conf",
                "systemctl daemon-reload",
                "nft delete table inet spool_guard",
            )
            assert not ask("on")
            host.succeed(f"test -e {KEPT}/off")
            host.fail("systemctl is-active spool-wifi.service")
            host.succeed(f"rm -r {drop_in}", "systemctl daemon-reload")

        with subtest("it comes back with them"):
            assert ask("on")
            wifi_is("active")
            host.fail(f"test -e {KEPT}/off")
            wait_for_reading(".off == null and .rules and .wifi and .got_past == 0")

        # The watcher looks every ten seconds. Whoever takes the rules away in between has to look first.
        def make_a_hole_that_nobody_sees() -> None:
            """Lets packets past the first wall while the watcher cannot look."""
            pass_packets_on()
            host.succeed(
                # Not while it has its turn, or nobody else could look either.
                f"flock {RUN}/lock systemctl kill --signal=STOP spool-guard-watch.service",
                "nft flush chain inet spool_guard first_wall",
            )
            host.wait_until_succeeds(
                "nft --json list counter inet spool_guard got_past"
                " | jq --exit-status '[.nftables[].counter // empty | .packets] != [0]'",
                timeout=30,
            )
            host.fail(f"test -e {KEPT}/off")

        with subtest("other rules do not make anybody forget what the old ones have caught"):
            make_a_hole_that_nobody_sees()
            host.succeed("systemctl reload spool-guard.service")
            assert counters()["got_past"] == 0, "these are other rules"
            host.succeed(f"jq --exit-status '.packets > 0' {KEPT}/off")
            host.succeed("systemctl kill --signal=CONT spool-guard-watch.service")
            wifi_is("inactive")
            wait_for_reading(".off != null")
            assert ask("on")
            wifi_is("active")

        with subtest("a restart does not either"):
            make_a_hole_that_nobody_sees()
            host.shutdown()
            host.start()
            host.wait_for_unit("spool-guard-watch.service")
            host.wait_for_unit("multi-user.target")
            wait_for_reading(".off.packets > 0 and .rules")
            host.fail("systemctl is-active spool-wifi.service")
            assert ask("on")
            wifi_is("active")

        with subtest("without a radio nobody can be let in or pinned"):
            assert not ask("open")
            assert not ask("pin")

        with subtest("the console itself runs with these settings, and sees the guard"):
            host.succeed("rm -r /run/spool")
            host.start_job("spool.service")
            host.wait_until_succeeds("curl --fail --silent http://127.0.0.1:8092/health", timeout=60)
            host.succeed("curl --fail --silent http://127.0.0.1:8092/ | grep --quiet '<title>'")
            assert "/run/spool-guard" in host.succeed("cat /etc/spool/spool.conf")
            host.succeed("systemctl stop spool.service")

        # The counterpart to everything above: the packets really would have arrived.
        with subtest("without the rules it gets out, and the watcher sees that they are missing"):
            host.succeed(
                "sysctl net.ipv4.ip_forward=1 net.ipv4.conf.printer0.forwarding=1",
                "sysctl net.ipv4.conf.all.rp_filter=0 net.ipv4.conf.printer0.rp_filter=0",
                "iptables --table mangle --flush nixos-fw-rpfilter || true",
                "nft delete table inet spool_guard",
            )
            for machine in [home, internet]:
                machine.wait_until_succeeds(f"grep --quiet --binary-files=text {MARK} /tmp/heard", timeout=60)
            host.wait_until_succeeds(f"jq --exit-status '.packets == 0' {KEPT}/off", timeout=15)
            wifi_is("inactive", timeout=15)
      '';
    }
  );

  wifi = pkgs.testers.runNixOSTest {
    name = "wifi";

    nodes.host = { lib, ... }: {
      imports = [ guardIsHere ];
      # Three radios that hear each other: the server's, the printer's, and that of another device.
      boot.kernelModules = [ "mac80211_hwsim" ];
      boot.extraModprobeConfig = "options mac80211_hwsim radios=3";
      services.spool.wifi.radio = { MACAddress = "02:00:00:00:00:00"; };
      environment.systemPackages = [ pkgs.iw pkgs.wpa_supplicant ];
    };

    testScript = common + ''
      # The addresses of the simulated radios.
      PRINTER = "02:00:00:00:01:00"


      def move(device: str, card: str) -> None:
          """Gives a device a network of its own, so that it is as far away as a real one."""
          radio = host.succeed(f"cat /sys/class/net/{card}/phy80211/name").strip()
          host.succeed(f"ip netns add {device}", f"iw phy {radio} set netns name {device}")


      def join(device: str, card: str, password: str) -> None:
          host.succeed(
              f"rm -f /tmp/{device}.log",
              f"wpa_passphrase ${network} {password} > /tmp/{device}.conf",
              f"ip netns exec {device} wpa_supplicant -B -i {card} -c /tmp/{device}.conf"
              f" -C /run/{device} -f /tmp/{device}.log",
          )


      def tell(device: str, card: str, what: str) -> str:
          # Its own end of the line would otherwise be in a folder that only a service of NixOS makes.
          return f"wpa_cli -s /tmp -p /run/{device} -i {card} {what}"


      def leave(device: str, card: str) -> None:
          host.succeed(tell(device, card, "terminate"))
          host.wait_until_fails(f"test -e /run/{device}/{card}", timeout=30)


      def is_in(device: str, card: str) -> str:
          return f"{tell(device, card, 'status')} | grep --quiet wpa_state=COMPLETED"


      def is_sent_away(device: str, card: str) -> None:
          """It has tried more than once, and is still not in."""
          events = "CTRL-EVENT-(DISCONNECTED|ASSOC-REJECT|AUTH-REJECT|SSID-TEMP-DISABLED)"
          tried = f"test $(grep --count --extended-regexp '{events}' /tmp/{device}.log) -ge 2"
          host.wait_until_succeeds(tried, timeout=120)
          host.fail(is_in(device, card))


      def may_join() -> list[str]:
          lines = host.succeed(f"cat {KEPT}/keys").splitlines()
          return [line.split()[0] for line in lines if not line.startswith("#")]


      host.wait_for_unit("spool-guard-watch.service")
      wifi_is("active")
      password = host.succeed(f"cat {KEPT}/password").strip()
      move("printer", "wlan1")
      move("laptop", "wlan2")

      with subtest("a wrong password does not get in"):
          join("laptop", "wlan2", "not-the-right-password")
          is_sent_away("laptop", "wlan2")
          leave("laptop", "wlan2")
          assert not reading()["joined"]

      with subtest("the right one does, and brings an address"):
          join("printer", "wlan1", password)
          host.wait_until_succeeds(is_in("printer", "wlan1"), timeout=60)
          address = "ip netns exec printer ${lib.getExe pkgs.busybox} udhcpc -i wlan1 -fnq -s ${pkgs.writeShellScript "say-address" ''
            [ "$1" != bound ] || echo "got $ip"
          ''}"
          assert "got ${printer}\n" in host.succeed(address)
          wait_for_reading(".joined and .wifi")

      with subtest("the Wi-Fi comes back when the driver of the radio starts again"):
          # A radio that goes into another network for a moment looks the same to the server.
          radio = host.succeed("cat /sys/class/net/printer0/phy80211/name").strip()
          host.succeed("ip netns add away", f"iw phy {radio} set netns name away")
          wifi_is("inactive")
          wait_for_reading(".off == null and (.wifi | not)")
          host.succeed(f"ip netns exec away iw phy {radio} set netns 1")
          wifi_is("active")
          host.wait_until_succeeds(is_in("printer", "wlan1"), timeout=120)
          wait_for_reading(".joined and .wifi")

      with subtest("nobody else is let in while the printer is there"):
          assert not ask("open")

      with subtest("once it is pinned, the right password is not enough for another device"):
          assert may_join() == ["00:00:00:00:00:00"]
          assert ask("pin")
          assert may_join() == [PRINTER]
          host.succeed(is_in("printer", "wlan1"))
          join("laptop", "wlan2", password)
          is_sent_away("laptop", "wlan2")

      with subtest("until the console asks for it, and the printer is away"):
          leave("printer", "wlan1")
          wait_for_reading(".joined | not")
          assert ask("open")
          assert may_join() == [PRINTER, "00:00:00:00:00:00"]
          host.wait_until_succeeds(is_in("laptop", "wlan2"), timeout=120)
          assert not ask("open"), "somebody is there now"

      with subtest("a restart of the server ends that"):
          host.shutdown()
          host.start()
          host.wait_for_unit("spool-guard-watch.service")
          wifi_is("active")
          assert may_join() == [PRINTER]
    '';
  };
}
