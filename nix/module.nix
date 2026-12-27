# The console of the 3D printer as a service, and the printer's own Wi-Fi with the guard around it.
#
#   services.spool = {
#     enable = true;
#     address = "https://server.example.ts.net:8092";
#     wifi = { enable = true; radio.Driver = "brcmfmac"; country = "US"; };
#   };
#
# docs/install/nixos.md goes through it step by step. The units come with the packages and are the same on
# every Linux. This writes their settings, and says when they start.
{ config, lib, pkgs, ... }:
let
  inherit (lib) mkEnableOption mkIf mkMerge mkOption mkPackageOption types;
  cfg = config.services.spool;
  inherit (cfg) wifi;

  # The files in crates/guard/files have names between two @ in place of the values. This fills them in the way
  # in which crates/guard/src/settings.rs does.
  parts = builtins.match "([0-9]+\\.[0-9]+\\.[0-9]+\\.)([0-9]+)/30" wifi.address;
  inThatNetwork = number: "${lib.head parts}${toString (lib.toInt (lib.last parts) + number)}";
  printer = inThatNetwork 1;

  settings = lib.concatMapAttrsStringSep "" (name: value:
    lib.optionalString (value != null && value != "") "${name} = ${toString value}\n");

  released = pkgs.callPackage ./package.nix { inherit (cfg) release; };
in
{
  options.services.spool = {
    enable = mkEnableOption "SPOOL, a private console for a Bambu Lab printer";
    package = mkPackageOption pkgs "spool" { };
    release = mkOption {
      type = types.nullOr (types.strMatching "[0-9a-f]{64}");
      default = null;
      example = "0000000000000000000000000000000000000000000000000000000000000000";
      description = ''
        Loads the finished programs of a release, so that a small machine does not have to compile them. This is
        the checksum of `spool-<version>-linux-<processor>.tar.gz`, as it stands in the file `SHA256SUMS` of the
        release. The module has to come from the same release.
      '';
    };

    port = mkOption {
      type = types.port;
      default = 8092;
      description = "Where it listens, on this machine only.";
    };
    address = mkOption {
      type = types.str;
      default = "";
      example = "https://server.example.ts.net:8092";
      description = ''
        Where the phone finds the app. A program such as `tailscale serve` listens there, passes everything on to
        the port on this machine, and says in a header who is asking. Without an address only this machine can
        open the app.
      '';
    };
    loginHeader = mkOption {
      type = types.str;
      default = "Tailscale-User-Login";
      example = "Remote-User";
      description = "The header in which that program says who is asking.";
    };
    owner = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "you@example.com";
      description = "The login that may use the app. Otherwise it is whoever connects the printer.";
    };
    ntfy = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "http://127.0.0.1:2586/printer";
      description = ''
        The address of the ntfy topic that the alerts go to. With `wifi.enable` it has to be on this machine,
        because the console reaches nothing else then.
      '';
    };
    ntfyTokenFile = mkOption {
      type = types.nullOr types.path;
      default = null;
      example = "/run/secrets/ntfy-token";
      description = "A file with the token for it, if it wants one. Only root has to be able to read it.";
    };
    settings = mkOption {
      type = types.attrsOf (types.oneOf [ types.str types.int types.path ]);
      default = { };
      example = { printer = "192.0.2.20"; };
      description = "More options of `spool`, by the names that `spool --help` has for them.";
    };

    wifi = {
      enable = mkEnableOption ''
        a Wi-Fi of the printer's own on this machine, from which nothing leads anywhere. It needs a radio that
        nothing else uses'';
      package = mkPackageOption pkgs "spool-guard" { };
      radio = mkOption {
        type = types.attrsOf types.str;
        default = { };
        example = { Driver = "brcmfmac"; };
        description = "How to tell the radio, in the words of the section `Match` of {manpage}`systemd.link(5)`.";
      };
      country = mkOption {
        type = types.strMatching "[A-Z]{2}";
        example = "US";
        description = "Where the machine is. Each country has its own rules for radios.";
      };
      network = mkOption {
        type = types.strMatching "[A-Za-z0-9 ._-]{1,32}";
        default = "printer-only";
        description = "The name of the Wi-Fi.";
      };
      channel = mkOption {
        type = types.ints.between 1 13;
        default = 6;
        description = "1, 6 or 11: whichever is quietest where the printer stands.";
      };
      capabilities = mkOption {
        type = types.listOf (types.strMatching "[A-Z0-9+-]+");
        default = [ ];
        example = [ "SHORT-GI-20" ];
        description = "What the radio can do beyond the usual, in the words of hostapd.";
      };
      address = mkOption {
        type = types.strMatching "[0-9]+\\.[0-9]+\\.[0-9]+\\.[0-9]+/30";
        default = "10.77.0.1/30";
        description = "This machine's address there: the first in a private network of four that nothing else uses.";
      };
    };
  };

  config = mkIf cfg.enable (mkMerge [
    {
      # The rules around the printer know the console by this number.
      users.users.spool = { isSystemUser = true; group = "spool"; uid = 450; };
      users.groups.spool.gid = 450;

      services.spool.settings = {
        inherit (cfg) port address;
        owner = mkIf (cfg.owner != null) cfg.owner;
        login-header = mkIf (cfg.address != "") cfg.loginHeader;
        ntfy = mkIf (cfg.ntfy != null) cfg.ntfy;
        ntfy-token = mkIf (cfg.ntfyTokenFile != null) "/run/credentials/spool.service/ntfy";
      };
      environment.etc."spool/spool.conf".text = settings cfg.settings;
      systemd.packages = [ cfg.package ];
      systemd.services.spool = {
        wantedBy = [ "multi-user.target" ];
        restartTriggers = [ config.environment.etc."spool/spool.conf".source ];
        serviceConfig.LoadCredential = mkIf (cfg.ntfyTokenFile != null) "ntfy:${cfg.ntfyTokenFile}";
      };
    }

    (mkIf (cfg.release != null) {
      services.spool = {
        package = released.spool;
        wifi.package = released.spool-guard;
      };
    })

    (mkIf wifi.enable {
      assertions = [
        {
          assertion = !config.networking.nftables.flushRuleset;
          message = "networking.nftables.flushRuleset would also clear the rules around the 3D printer.";
        }
        {
          assertion = wifi.radio != { };
          message = "services.spool.wifi.radio has to say which radio the 3D printer gets.";
        }
      ];

      # -- The console --
      services.spool.settings = {
        inherit printer;
        inherit (wifi) network;
        guard = "/run/spool-guard";
      };
      systemd.services.spool = {
        after = [ "spool-guard-watch.service" ];
        serviceConfig = {
          # It reads what the printer sends, so it would be the way out for a printer that was manipulated. The
          # rules of the guard say the same once more.
          IPAddressDeny = "any";
          IPAddressAllow = [ "localhost" printer ];
          # Programs that would look up names on the internet for it, and the one that knows a VPN.
          InaccessiblePaths = [ "-/run/dbus" "-/run/nscd" "-/run/systemd/resolve" "-/run/tailscale" ];
        };
      };

      # -- The guard --
      environment.etc."spool/guard.conf".text = settings {
        inherit (wifi) address channel country network;
        capabilities = lib.concatStringsSep " " wifi.capabilities;
        service = config.users.users.spool.uid;
      };
      environment.systemPackages = [ wifi.package ];
      systemd.packages = [ wifi.package ];
      systemd.services = {
        spool-guard = {
          path = [ pkgs.nftables ];
          wantedBy = [ "sysinit.target" ];
          # Other rules are loaded without a restart, so the Wi-Fi stays on when a new system is activated.
          reloadIfChanged = true;
          restartTriggers = [ config.environment.etc."spool/guard.conf".source ];
        };
        spool-guard-watch = {
          path = [ pkgs.nftables ];
          wantedBy = [ "multi-user.target" ];
        };
        spool-guard-ask.path = [ pkgs.nftables ];
        spool-wifi = {
          wantedBy = [ "sys-subsystem-net-devices-printer0.device" ];
          restartTriggers = [ config.environment.etc."spool/guard.conf".source ];
        };
      };
      systemd.paths.spool-guard-ask.wantedBy = [ "multi-user.target" ];

      # -- The radio and its address --
      # It always gets this name, and everything goes by it. So if the radio is missing, or called something
      # else, there is no network for the printer at all.
      systemd.network = {
        enable = true;
        # Without other networks of its own it would wait for one in vain.
        wait-online.enable = mkIf (!config.networking.useNetworkd) (lib.mkDefault false);
        # And what others have set up, such as the routes of a VPN, would not be its business.
        config.networkConfig = mkIf (!config.networking.useNetworkd) {
          ManageForeignRoutes = lib.mkDefault false;
          ManageForeignRoutingPolicyRules = lib.mkDefault false;
        };
        links."10-spool-printer" = {
          matchConfig = wifi.radio;
          linkConfig.Name = "printer0";
        };
        units."20-spool-printer.network".text =
          builtins.replaceStrings [ "@ADDRESS@" ] [ wifi.address ]
            (builtins.readFile ../crates/guard/files/printer.network);
      };
      # What the radio may do in this country.
      hardware.wirelessRegulatoryDatabase = true;
      networking.networkmanager.unmanaged = [ "interface-name:printer0" ];
      networking.dhcpcd.denyInterfaces = [ "printer0" ];
      # The printer asks for its address. The rules of the guard let nothing else through.
      networking.firewall.interfaces.printer0.allowedUDPPorts = [ 67 ];
      # Otherwise it could find out this machine's other addresses by asking for each of them.
      boot.kernel.sysctl."net.ipv4.conf.printer0.arp_ignore" = 1;
      boot.extraModprobeConfig = builtins.readFile ../crates/guard/files/modprobe.conf;
    })
  ]);
}
