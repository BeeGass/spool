<div align="center">

<img src="crates/app/static/icons/icon.svg" width="84" alt="">

<h1>SPOOL</h1>

<p><strong>Secure Printer Operations, Off-Line</strong></p>

A private console for a Bambu Lab 3D printer: no account, no cloud,<br>on your own hardware, with an app that feels at home on your phone.

[![CI](https://github.com/BeeGass/spool/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/BeeGass/spool/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/BeeGass/spool?label=release&color=f15a38)](https://github.com/BeeGass/spool/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-3987e5)](LICENSE)

[Try it](#try-it-without-a-printer) · [Install](#install) · [Documents](docs/README.md) · [How the printer is kept in](docs/explanation/isolation.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.webp">
  <img src="docs/assets/hero-light.webp" width="1020" alt="The app on a phone that folds. Unfolded: the live picture of a print, layer 431 of 500, 27 minutes left, and the keys Pause, Skip a part, Speed and Stop. Folded: the page Log with a large 0 and the words Nothing got out.">
</picture>

</div>

A Bambu Lab printer comes with somebody else's account, app and cloud. SPOOL takes their place with one program on a computer that you own. On Linux it also gives the printer **a Wi-Fi of its own from which nothing leads anywhere**, counts everything that the printer tries, and switches that Wi-Fi off should anything ever get through.

- **Everything from the phone.** Look at the bed, start, pause, skip a part, change the speed. Load and dry filament, set heat and fans, watch the timelapse. Files come straight from OrcaSlicer.
- **The live picture without a detour.** It goes from the printer through your computer to your phone, and nobody else is in between.
- **It tells you.** An alert with a picture when a print is done or needs you, with a Pause key that works for that print and no other.
- **It waits for you.** Nothing starts by itself. Somebody ticks "The bed is clear" before every print, and the page says "Paused" when the printer has said so, not when you have pressed.
- **It keeps the printer in.** Two walls in the Linux kernel, a watcher that looks every ten seconds, and one large number that should always be 0.
- **Made for a phone that folds**, and for every other phone, tablet and computer.

SPOOL is for the **X2D**, with or without an AMS.

## Try it without a printer

SPOOL brings a printer made of software, in the middle of a print. Nothing of it is real, and nothing is kept:

```console
$ nix run github:BeeGass/spool
The app      http://127.0.0.1:8092
The printer  http://127.0.0.1:52210/ says what it can be told
Type         `alarm`, or `skip 20` to let 20 minutes pass, or Ctrl-C to end it
```

From a package or with Homebrew it is `spool try --open`, and with Docker `docker run --rm -it --network host ghcr.io/beegass/spool try`. [Getting started](docs/getting-started.md) goes through it step by step.

## A look around

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/pages-dark.webp">
  <img src="docs/assets/pages-light.webp" width="1020" alt="Three pages on a folded phone. A file with its picture, its spools and the tick The bed is clear. The four slots of the AMS with what is left on each spool. Heat for both nozzles and the bed, with scales that can be dragged.">
</picture>

*Start a file with the spools that it needs. See what is left on each spool. Drag a scale to set the heat.*

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/trouble-dark.webp">
  <img src="docs/assets/trouble-light.webp" width="1020" alt="Three pages for when something is wrong. The printer has paused itself and says why. The filament has run out, with three steps. The guard has switched the Wi-Fi off and says what got past the first wall.">
</picture>

*When something is wrong, the page says what it is, what is safe, and what to do.*

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/held-dark.webp">
  <img src="docs/assets/held-light.webp" width="1020" alt="A phone that stands half open on a table, with the picture on the upper half and the keys on the lower one, and a phone on its side that shows only the picture.">
</picture>

*Half open on the table, the picture stands and the keys lie. On its side, the picture has the whole screen.*

</div>

[Everyday use](docs/using.md) has the rest.

## In numbers

| 0.3 s | 0.1 s | 365 KB | 13 MB |
| :---: | :---: | :---: | :---: |
| from the icon to what the printer does now | that the live picture is behind | that a phone loads, once | of memory on the server |

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/speed-dark.svg">
  <img src="docs/assets/speed-light.svg" width="840" alt="How fast the app answers: a bar for each time, on a track that ends at its limit.">
</picture>

<br><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/weight-dark.svg">
  <img src="docs/assets/weight-light.svg" width="410" alt="What a phone loads once, 365 KB altogether, most of it the program.">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/memory-dark.svg">
  <img src="docs/assets/memory-light.svg" width="410" alt="Memory on the server during one hour of a print with two phones: SPOOL needs 13 MB, go2rtc 23 MB, and both lines are flat.">
</picture>

</div>

Measured against the printer made of software. [Speed and feel](docs/explanation/speed-and-feel.md) says how, and has the table.

## How the printer is kept in

```mermaid
flowchart LR
  phone["Your phone"] -- "over your VPN" --> console
  slicer["OrcaSlicer"] -- "sliced files" --> console
  subgraph server["Your server"]
    console["Console<br/>no rights"] ~~~ guard["Guard<br/>rules in the kernel, a watcher"]
  end
  console <-- "commands, files, picture" --> printer["Printer<br/>alone in its Wi-Fi"]
  printer -. "everything else:<br/>dropped and counted" .-x net["Home network, internet"]
```

The printer can answer and never begin. It gets an address and no router, no name server and no clock. A second wall stands behind the first, and it only ever sees a packet if the first one is broken. Then the Wi-Fi goes off and stays off, and your phone says so. A [model of the rules in Lean](models/Walls.lean) proves for every possible packet that nothing gets past them, and virtual machines try the real rules with real packets on every change. [Isolation](docs/explanation/isolation.md) explains it wall by wall.

## Install

Everything is there for `x86_64` and `aarch64`, in the [latest release](https://github.com/BeeGass/spool/releases/latest).

| System | | Own Wi-Fi and guard |
| --- | --- | :---: |
| [Debian, Ubuntu, Raspberry Pi OS](docs/install/linux.md) | `sudo apt install ./spool_0.1.0-1_amd64.deb` | Yes |
| [Fedora, Rocky, Alma](docs/install/linux.md) | `sudo dnf install --nogpgcheck ./spool-0.1.0-1.x86_64.rpm` | Yes |
| [openSUSE](docs/install/linux.md) | `sudo zypper install --allow-unsigned-rpm ./spool-0.1.0-1.x86_64.rpm` | Yes |
| [Arch](docs/install/linux.md) | `sudo pacman -U spool-0.1.0-1-x86_64.pkg.tar.zst` | Yes |
| [Alpine](docs/install/linux.md) | `sudo apk add --allow-untrusted ./spool_0.1.0-r1_x86_64.apk` | |
| [NixOS](docs/install/nixos.md) | `services.spool.enable = true;` | Yes |
| [macOS](docs/install/macos.md) | `brew tap beegass/spool https://github.com/BeeGass/spool`<br>`brew install beegass/spool/spool` | |
| [Windows](docs/install/windows.md) | `spool-0.1.0-windows-x86_64.msi` | |
| [Container](docs/install/container.md) | `docker run … ghcr.io/beegass/spool` | |

Without the guard, your router has to keep the printer from the internet, and the app does not claim anything else. Then [set up the printer](docs/printer-setup.md) and put the app [on your phone](docs/phone.md).

## How sure is this

> [!WARNING]
> **Nobody has tried SPOOL with a real printer yet.** What it knows about the printer was read in public sources and rebuilt in software. Stay with it for the first prints, and [tell how it went](https://github.com/BeeGass/spool/issues/new?template=printer.yml), also if everything worked.

What stands behind it so far, and runs again on every change:

| | |
| --- | --- |
| **Tests** | More than 560, on Linux, macOS and Windows |
| **Models and proofs** | Five models in TLA+ and two files of proofs in Lean. They found [sixteen faults](docs/explanation/safety.md#what-was-proven-and-what-that-changed) in a program that had passed all its tests |
| **Pages** | 66 states of the pages, on up to six screens each, in dark and in daylight: contrast, size of the keys, names for screen readers, nothing cut off |
| **Fingers** | 20 plays on two screens: press, drag, flick, pinch |
| **The guard** | Virtual machines with a printer that tries everything to get out, and with simulated radios |
| **Packages** | Each one installed, started and removed on a fresh system |

[Safety](docs/explanation/safety.md) lists every promise, what it rests on, and what only a real printer can show.

## Documents

| | |
| --- | --- |
| **Begin** | [Getting started](docs/getting-started.md) · [Set up the printer](docs/printer-setup.md) · [On the phone](docs/phone.md) |
| **Use** | [Everyday use](docs/using.md) · [When something is wrong](docs/troubleshooting.md) |
| **Look up** | [Configuration](docs/reference/configuration.md) · [The HTTP API](docs/reference/http-api.md) · [The printer's language](docs/reference/printer-protocol.md) |
| **Understand** | [Isolation](docs/explanation/isolation.md) · [Safety](docs/explanation/safety.md) · [Architecture](docs/explanation/architecture.md) · [Speed and feel](docs/explanation/speed-and-feel.md) |
| **Take part** | [Contributing](CONTRIBUTING.md) · [Development](docs/development.md) · [Security](SECURITY.md) · [For programs that write code](AGENTS.md) |

## Thanks, and license

SPOOL builds on what others have found out about these printers, above all [ha-bambulab](https://github.com/greghesp/ha-bambulab), [bambu-lan](https://github.com/canndurmaz/bambu-lan), [Bambu Studio](https://github.com/bambulab/BambuStudio), [OrcaSlicer](https://github.com/OrcaSlicer/OrcaSlicer) and [an owner's report](https://robig.net/blog/posts/connect-to-bambulab-x2d-on-lan-only-mode/). [go2rtc](https://github.com/AlexxIT/go2rtc) brings the live picture, and [Leptos](https://leptos.dev) draws the pages. The letters are [Inter](https://github.com/rsms/inter) and [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono). The photo in place of the camera is by Fawaz.tairou, [CC BY 4.0](docs/assets/README.md#the-photo).

[MIT license](LICENSE). SPOOL is not affiliated with Bambu Lab. X2D and AMS are names of their products.
