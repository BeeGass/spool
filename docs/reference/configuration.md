# Configuration

Every option of `spool` and `spool-guard`, where files are, and what is kept. The defaults are made so that `spool` runs without any of this.

## Two ways to set something

On the command line, or in a file. The names are the same, and the command line wins:

```sh
spool --port 8093 --ntfy https://ntfy.sh/a-name-nobody-guesses
```

```ini
# spool.conf
port = 8093
ntfy = https://ntfy.sh/a-name-nobody-guesses
```

A line that begins with `#` is a comment. `~/` at the beginning of a path is your home folder. Quotes around a value are allowed. A name that does not exist is an error, and `spool` says which:

```console
$ spool --prot 8093
spool: there is no option --prot. `spool --help` has all of them
```

Which file that is depends on how SPOOL was started:

| Started | The file |
| --- | --- |
| As the service of a Linux package | `/etc/spool/spool.conf`. After a change: `sudo systemctl restart spool` |
| With `--config <file>` | That one |
| In any other way | `spool.conf` in the [state folder](#where-things-are), if it is there |

## `spool`

| Option | Default | What it does |
| --- | --- | --- |
| `--config <file>` | `spool.conf` in the state folder | Reads options from a file first |
| `--open` | | Opens the app in the browser. If `spool` runs already, only that. Not in the file |
| `--port <number>` | `8092` | Where it listens. Always on `127.0.0.1` only |
| `--printer <address>` | The app asks | The printer's address, if that never changes |
| `--address <https://…>` | | Where other devices find the app. Without it only this computer gets in. See [On the phone](../phone.md) |
| `--login-header <name>` | `Tailscale-User-Login` | The header in which the program in between says who is asking |
| `--owner <login>` | Whoever connects the printer | The one login that may use the app |
| `--ntfy <address>` | | The ntfy topic for the alerts, `http` or `https` |
| `--ntfy-token <file>` | | A file with the token for it |
| `--state <folder>` | [Below](#where-things-are) | Where everything is kept |
| `--run <folder>` | [Below](#where-things-are) | For files that nobody needs after a restart |
| `--guard <folder>` | | Where the guard writes. `spool-guard setup` sets it, together with `--network` and `--printer` |
| `--network <name>` | `printer-only` | The name of the printer's Wi-Fi |
| `--wifi-password <file>` | `/var/lib/spool-wifi/password` | The file with its password |
| `--pages <folder>` | Next to the program | The app |
| `--texts <file>` | Next to the program | The texts for the printer's messages. Without them the app shows their numbers |
| `--go2rtc <program>` | Next to the program, then the `PATH` | For the live picture |
| `--ffmpeg <program>` | The `PATH` | For single pictures |
| `--commands-port`, `--files-port`, `--camera-port` | `8883`, `990`, `322` | Other ports of the printer, for a printer made of software |

`spool --version` and `spool --help` do what they say. Wrong words end with exit code 2, everything else that goes wrong with 1.

### `spool try`

Shows the app with a printer made of software and an example evening. It keeps nothing, and nothing in it is real. It takes `--open`, `--port`, `--address`, `--login-header` and the four options for what came with it, and:

| Option | What it does |
| --- | --- |
| `--scene <name>` | What the printer is doing: `ready`, `preparing`, `printing`, `parts`, `paused`, `look`, `look-parts`, `ran-out`, `finished`, `stopped`, `loading`, `asks`, `stuck`, `drying` |
| `--photo <file>` | A photo for its camera |
| `--unguarded` | Without the guard, as on most computers |

While it runs, type `alarm` to play a packet that got past the first wall, or `skip 20` to let 20 minutes pass.

### `spool pretend`

Runs only that printer, with its three encrypted services, for testing other programs with it. It prints where it listens, its serial number and its access code.

| Option | Default | What it does |
| --- | --- | --- |
| `--listen <address>` | `127.0.0.1` | Where it listens |
| `--commands-port`, `--files-port`, `--camera-port` | Any that is free | Its ports |
| `--control-port` | Any that is free | For this computer only. Its first page says what the printer can be told, from another scene to a broken stick |
| `--scene`, `--photo`, `--ffmpeg` | | As above |
| `--speed <times>` | `1` | How many times faster than a real one it is. 0 lets time stand still |
| `--code`, `--serial` | `12345678`, `20P9AA000000001` | Its access code and its serial number |
| `--samples` | | Puts some sliced files on its stick |

## `spool-guard`

Linux only, with systemd. `sudo spool-guard setup --country US` writes `/etc/spool/guard.conf` and everything that belongs to it, `sudo spool-guard remove` takes it away again. On NixOS the [module](#nixos) does both.

| Setting | Default | What it is |
| --- | --- | --- |
| `country` | | Two letters. Each country has its own rules for radios. This one is needed |
| `radio` | The one that is free | Only for `setup`, if there is more than one |
| `network` | `printer-only` | The name of the Wi-Fi |
| `channel` | `6` | 1, 6 or 11: whichever is quietest where the printer stands |
| `capabilities` | | What the radio can do beyond the usual, in the words of hostapd, such as `SHORT-GI-20` |
| `address` | `10.77.0.1/30` | The server's address in that Wi-Fi, in a network that nothing else uses. The printer gets the next one |
| `service` | `spool` | The user that the console runs as |

`spool-guard rules` prints the rules for the kernel with all of this filled in. The other commands are for the units of systemd.

| Unit | What it does |
| --- | --- |
| `spool.service` | The console |
| `spool-guard.service` | Loads the rules when the computer starts |
| `spool-guard-watch.service` | Reads what they have counted, every ten seconds |
| `spool-guard-ask.path`, `.service` | Waits for what the console asks for |
| `spool-wifi.service` | hostapd with the printer's Wi-Fi |

## Where things are

| | The state | For the present run |
| --- | --- | --- |
| The service on Linux | `/var/lib/spool` | `/run/spool` |
| Started by yourself on Linux | `$XDG_STATE_HOME/spool`, else `~/.local/state/spool` | `$XDG_RUNTIME_DIR/spool` |
| macOS | `~/Library/Application Support/spool` | The folder `run` in it |
| Windows | `%LOCALAPPDATA%\spool` | The folder `run` in it |
| The container | `/var/lib/spool` | `/run/spool` |

### What is kept

| In the state folder | What it is |
| --- | --- |
| `printer.json` | Serial number, access code and the hash of the certificate. Only the service's own user can read it |
| `owner`, `upload-key`, `settings.json` | Whose app it is, OrcaSlicer's key, and the switches of the Settings page |
| `files/` | The sliced files. New ones are only taken while more than 2 GB are free |
| `timelapses/` | Copies of the latest videos, 500 MB at most. The originals stay on the printer's stick until you delete them |
| `spools.json` | How much is left on the spools without a chip |
| `stick.json` | What the service has copied to the stick |
| `log/2026-12.jsonl` | One line of JSON for each event, one file for each month |
| `guard.json` | What the guard has stopped, for each hour of the last 60 days |

To take SPOOL to another computer, stop it and copy the folder. To forget the printer, delete `printer.json` and restart. To forget everything, delete the folder.

The guard keeps the Wi-Fi's password, the pinned device and a running alarm in `/var/lib/spool-wifi`, which only root can read.

## NixOS

The module has the same settings under `services.spool`:

| Option | Default | |
| --- | --- | --- |
| `enable` | `false` | |
| `package` | From this flake | |
| `release` | `null` | The checksum of a release, to [load its programs in place of compiling them](../install/nixos.md#without-compiling) |
| `port`, `address`, `loginHeader`, `owner`, `ntfy` | As above | |
| `ntfyTokenFile` | `null` | Only root has to be able to read it |
| `settings` | `{ }` | Every other option of `spool` by its name, such as `{ printer = "192.0.2.20"; }` |
| `wifi.enable` | `false` | The printer's own Wi-Fi with the guard |
| `wifi.radio` | | How to tell the radio, as in the section `Match` of `systemd.link(5)`: `{ Driver = "brcmfmac"; }` |
| `wifi.country`, `wifi.network`, `wifi.channel`, `wifi.capabilities`, `wifi.address` | As above | `capabilities` is a list |

[Install on NixOS](../install/nixos.md) has a complete example.
