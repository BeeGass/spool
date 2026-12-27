# Getting started

In this tutorial you see the whole app on your own computer, follow a print to its end, and play an alarm. It takes a few minutes and needs no printer: SPOOL brings one made of software, with an example evening. Nothing of it is real, and nothing is kept.

## 1. Get the program

Take what fits your computer:

```sh
# Any system with Nix. It runs step 2 as well
nix run github:BeeGass/spool
```

```sh
# macOS, and Linux with Homebrew
brew tap beegass/spool https://github.com/BeeGass/spool
brew install beegass/spool/spool
```

```sh
# Linux with Docker. It runs step 2 as well
docker run --rm --interactive --tty --network host ghcr.io/beegass/spool try
```

On Windows and for the package managers of Linux, take the file for your system from the [latest release](https://github.com/BeeGass/spool/releases/latest). The pages under [Install](README.md#begin) go through each system.

## 2. Start it

```console
$ spool try --open
The app      http://127.0.0.1:8092
The printer  http://127.0.0.1:52210/ says what it can be told
Type         `alarm`, or `skip 20` to let 20 minutes pass, or Ctrl-C to end it
```

Your browser opens the app. It is 21:07 on an evening in December, and a globe trophy is on layer 431 of 500. The picture comes from the software printer, and it moves.

## 3. Use it

Touch what you like. Three things are worth a try:

1. **Pause the print.** The key says "Pausing" first. Only when the printer has reported it, the page says "Paused". Then resume it.
2. **Open Control.** The keys for moving are locked while it prints. Touch one, and it says why.
3. **Open Files, then `hinge-bracket`.** "Start print" is locked too: something is printing, and nobody has looked at the bed yet.

Now let time pass. Type this in the terminal, not in the browser, and keep an eye on the page:

```console
skip 30
On the phone globe-trophy is finished: 3 h 27 min, 68 g. The bed is still 58°. (with a picture)
```

The layers climb as in a film, and the last line is the alert that your phone would get. Back at `hinge-bracket`, tick "The bed is clear", and the key unlocks.

## 4. Play an alarm

The app of this example behaves as if the printer had its own Wi-Fi with the guard around it. Type:

```console
alarm
On the phone The guard needs a look: 3 packets got past the first wall. The printer’s Wi-Fi is off.
```

The whole app turns to one page: a packet got further than it should, and the Wi-Fi went off by itself. It says how many packets there were and where they were going. This is the page you should never see for real.

End everything with <kbd>Ctrl</kbd>+<kbd>C</kbd>.

## 5. Look at another moment

There are fourteen of them, from an empty bed to a filament that is stuck:

```sh
spool try --open --scene ran-out
```

If you mistype one, it names them all:

```console
$ spool try --scene lunch
spool: --scene lunch: There is no scene lunch. These are there: ready, preparing, printing, parts, paused, look, look-parts, ran-out, finished, stopped, loading, asks, stuck, drying. `spool --help` has all of them
```

## Where to go from here

- **You have a printer.** Install SPOOL on the computer that stays on ([Linux](install/linux.md), [macOS](install/macos.md), [Windows](install/windows.md), [NixOS](install/nixos.md), [container](install/container.md)), then [set up the printer](printer-setup.md).
- **You want to hold it in your hand first.** [On the phone](phone.md#try-it-with-the-example) shows how to open this example there.
- **You wonder about all the locks.** [Safety](explanation/safety.md) has the reasons.
