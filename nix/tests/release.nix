# A machine that loads the finished programs of a release in place of compiling them. The archive of a release
# that does not exist yet has to be in the store already:
#
#   nix-store --add-fixed sha256 dist/spool-0.1.1-linux-x86_64.tar.gz
#   nix build --impure --file nix/tests/release.nix --argstr release <its SHA-256>
{ release, flake ? builtins.getFlake (toString ../..) }:
let
  pkgs = import flake.inputs.nixpkgs { system = "x86_64-linux"; };
in
pkgs.testers.runNixOSTest {
  name = "release";

  nodes.machine = {
    imports = [ flake.nixosModules.default ];
    services.spool = {
      enable = true;
      inherit release;
      wifi = { enable = true; country = "US"; radio.Driver = "mac80211_hwsim"; };
    };
    boot.kernelModules = [ "mac80211_hwsim" ];
    networking.useDHCP = false;
    environment.systemPackages = [ pkgs.curl ];
  };

  testScript = ''
    with subtest("the service, the guard and the Wi-Fi run"):
        for unit in ["spool", "spool-guard", "spool-guard-watch", "spool-wifi"]:
            machine.wait_for_unit(f"{unit}.service")

    with subtest("the app is there, and nothing was compiled for it"):
        machine.wait_until_succeeds("curl --fail --silent http://127.0.0.1:8092/ | grep '<title>'", timeout=30)
        machine.succeed("systemctl cat spool.service | grep /nix/store/[^/]*-spool-[0-9.]*/bin/spool")
        print(machine.succeed("spool-guard --version; journalctl --no-pager --unit 'spool*'"))
  '';
}
