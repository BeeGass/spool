# Install on NixOS

You get the service as a module and, with a few more lines, the printer's own Wi-Fi with the guard around it.

## 1. Add the flake

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    spool = {
      url = "github:BeeGass/spool";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, spool, ... }: {
    nixosConfigurations.server = nixpkgs.lib.nixosSystem {
      modules = [
        ./hardware-configuration.nix
        ./configuration.nix
        spool.nixosModules.default
      ];
    };
  };
}
```

## 2. Switch it on

```nix
{
  services.spool.enable = true;
}
```

After `nixos-rebuild switch` the app is at `http://127.0.0.1:8092`, and only this machine can open it. For the phone it needs an address of its own, and for the alerts a topic. [On the phone](../phone.md) explains both:

```nix
{
  services.spool = {
    enable = true;
    address = "https://server.example.ts.net:8092";
    ntfy = "http://127.0.0.1:2586/printer";
  };
}
```

## 3. Give the printer its own Wi-Fi

The machine needs a radio that nothing else uses. Say how to tell it apart, in the words of the section `Match` of `systemd.link(5)`: by its driver, or by its address.

```nix
{
  services.spool.wifi = {
    enable = true;
    country = "US";
    radio.Driver = "brcmfmac";          # or: radio.MACAddress = "00:00:5e:00:53:07";
  };
}
```

This shows which driver a radio has:

```console
$ basename "$(readlink /sys/class/net/wlan0/device/driver)"
brcmfmac
```

**Restart the machine once**, because the radio gets its new name `printer0` only when it appears. Afterwards these three have to be `active`:

```console
$ systemctl is-active spool spool-guard-watch spool-wifi
active
active
active
```

The module takes care of the rules, of the address, of the firewall and of the order in which things start. `networking.nftables.flushRuleset` cannot be on together with it, because that would clear the rules of the guard as well. The module says so before anything is built.

Go on with [the printer itself](../printer-setup.md).

### On a Raspberry Pi

The radio has the driver `brcmfmac`, and it needs its driver files, which are not free software:

```nix
{ pkgs, ... }: {
  hardware.firmware = [ pkgs.raspberrypiWirelessFirmware ];
  nixpkgs.config.allowUnfree = true;
  services.spool.wifi.capabilities = [ "SHORT-GI-20" ];
}
```

It would take long to compile SPOOL there. It can [load the finished programs](#without-compiling) in place of that.

### If a warning says that DHCP is not set

It comes from NixOS when systemd-networkd looks after one card and something else after the others, and it is harmless. It goes away with `networking.useNetworkd = true`, if you want to have all of them there.

## Without compiling

A small machine can load the finished programs of a release, the same ones that the packages for other systems have. Take the flake of that release:

```nix
{
  inputs.spool.url = "github:BeeGass/spool/v0.1.1";
}
```

Then look up the checksum of the archive for your processor, and tell it the module:

```sh
curl -fsSL https://github.com/BeeGass/spool/releases/download/v0.1.1/SHA256SUMS | grep linux-aarch64
```

```nix
{
  services.spool.release = "0000000000000000000000000000000000000000000000000000000000000000";
}
```

For another version, change both of them.

## All options

[Configuration](../reference/configuration.md#nixos) lists them.

## Nix without NixOS

The flake also works on macOS and on any Linux with Nix:

```sh
nix run github:BeeGass/spool               # the example with a printer made of software
nix run github:BeeGass/spool#spool         # the real one, as long as it runs
nix profile install github:BeeGass/spool   # puts `spool` on your path
```
