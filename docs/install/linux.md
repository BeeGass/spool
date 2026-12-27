# Install on Linux

You get the service `spool` and, if you like, a Wi-Fi of the printer's own with a guard around it. The guard needs systemd and a radio that nothing else uses, and it is what makes SPOOL worth more than another app.

Take the file for your system from the [latest release](https://github.com/BeeGass/spool/releases/latest). Each one is there for `x86_64` and for `aarch64`, such as a Raspberry Pi with a 64-bit system.

## 1. Install the package

### Debian, Ubuntu, Raspberry Pi OS

```sh
sudo apt install ./spool_0.1.0-1_amd64.deb      # or _arm64.deb
```

### Fedora, Rocky, Alma

```sh
sudo dnf install --nogpgcheck ./spool-0.1.0-1.x86_64.rpm
```

### openSUSE

```sh
sudo zypper install --allow-unsigned-rpm ./spool-0.1.0-1.x86_64.rpm
```

### Arch

```sh
sudo pacman -U spool-0.1.0-1-x86_64.pkg.tar.zst
```

### Alpine

Without the guard, which needs systemd.

```sh
sudo apk add --allow-untrusted ./spool_0.1.0-r1_x86_64.apk
```

### Any other

Without a service and without the guard.

```sh
sudo tar -xzf spool-0.1.0-linux-x86_64.tar.gz -C /usr/local --strip-components=1
```

The packages carry no signature of their own, which is why some of these commands have to be told so. Instead every file of a release has a signed statement about the commit and the workflow that made it. GitHub's own program checks it:

```sh
gh attestation verify spool_0.1.0-1_amd64.deb --repo BeeGass/spool
```

## 2. Start it

```sh
sudo systemctl enable --now spool
```

On Alpine: `sudo rc-update add spool && sudo rc-service spool start`. See whether it runs:

```console
$ curl --fail http://127.0.0.1:8092/health && echo "it runs"
it runs
```

The app is at `http://127.0.0.1:8092`, and only this computer can open it. [On the phone](../phone.md) opens it for your phone, in a safe way.

The settings are in `/etc/spool/spool.conf`, and `sudo systemctl restart spool` reads them again. [Configuration](../reference/configuration.md) lists them all.

## 3. Give the printer its own Wi-Fi

Skip this if the computer reaches your home network by Wi-Fi and has no second radio, or if your router already keeps the printer in a network of its own.

You need `hostapd`, `nftables` and systemd-networkd. The last one comes with systemd on Debian, Ubuntu and Arch. It is a package of its own on Fedora (`systemd-networkd`) and openSUSE (`systemd-network`). Rocky and Alma have `hostapd` and `systemd-networkd` in EPEL.

```sh
sudo apt install hostapd nftables                      # Debian, Ubuntu
sudo dnf install hostapd nftables systemd-networkd     # Fedora
```

Then, with the two letters of your country:

```sh
sudo spool-guard setup --country US
```

It looks for a radio that is free, and says what is missing otherwise:

```console
$ sudo spool-guard setup --country US
spool-guard: wlan0 is what connects this computer to its own network, and the printer needs a radio for itself. Connect the computer with a cable, or plug in a second radio
```

**Restart the computer once.** The radio gets its new name `printer0` when it appears, and the rules are there before it.

```sh
sudo reboot
```

Afterwards, these three have to be `active`:

```console
$ systemctl is-active spool spool-guard-watch spool-wifi
active
active
active
```

The app now begins with the password of the new Wi-Fi. Go on with [the printer itself](../printer-setup.md).

What `setup` does is no secret: it writes `/etc/spool/guard.conf`, one file each for the name of the radio, its driver, its address, a kernel setting and the service, tells NetworkManager to leave the radio alone, and opens the port with which the printer asks for its address in `ufw` or `firewalld`, on that radio only. `sudo spool-guard remove` takes all of it back. [Isolation](../explanation/isolation.md) explains what the guard then does.

### If the signal is weak

The first thing to try is another place for the computer, or a USB radio with an antenna. `--channel 1`, `6` or `11` helps if the neighbours are loud: `sudo spool-guard setup --channel 11` changes only that, and a restart of the computer applies it.

## Update

Install the newer package in the same way. The service starts again with it. A print goes on meanwhile, because the printer has the file. The guard loads its rules in place, so there is never a moment without any.

## Remove

```sh
sudo apt remove spool        # keeps your files and settings
sudo apt purge spool         # deletes those as well
```

With the other package managers, `/var/lib/spool`, `/var/lib/spool-wifi` and `/etc/spool` stay until you delete them. If the printer had its own Wi-Fi, restart the computer once, so that the radio gets its old name back.
