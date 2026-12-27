# Install on macOS

You get the service and the app on a Mac that stays on, with an Apple or an Intel processor and macOS 13 or later. The guard is only for Linux. So with a Mac your router has to keep the printer from the internet, and [Isolation](../explanation/isolation.md#without-the-guard) says how.

## With Homebrew

```sh
brew tap beegass/spool https://github.com/BeeGass/spool
brew install beegass/spool/spool
```

This also installs ffmpeg, which makes the pictures for the alerts. For an Intel processor Homebrew has no finished one and would compile it for a long time. Then leave it out with `brew install beegass/spool/spool --without-ffmpeg`, and the alerts have only words.

Look at the app with a printer made of software first:

```sh
spool try --open
```

Then let it run now and whenever you log in:

```sh
brew services start spool
```

The app is at `http://127.0.0.1:8092`, and only this Mac can open it. Go on with [the printer itself](../printer-setup.md) and with [the phone](../phone.md).

A Mac that sleeps cannot watch over a print. The printer goes on by itself, but no alert comes. The energy settings of macOS have a switch against that.

## Settings

SPOOL keeps everything in `~/Library/Application Support/spool`. If there is a file `spool.conf` in that folder, it reads its settings from there:

```ini
address = https://mac.example.ts.net:8092
ntfy = https://ntfy.sh/a-name-nobody-guesses
```

Then `brew services restart spool`. [Configuration](../reference/configuration.md) lists all settings.

## Without Homebrew

Take `spool-0.1.0-macos-aarch64.tar.gz` for an Apple processor, or `-x86_64` for an Intel one, from the [latest release](https://github.com/BeeGass/spool/releases/latest):

```sh
mkdir -p ~/Applications/spool
tar -xzf ~/Downloads/spool-0.1.0-macos-aarch64.tar.gz -C ~/Applications/spool --strip-components=1
~/Applications/spool/bin/spool --open
```

Nobody has signed these programs with an account at Apple, so macOS refuses to start what a browser has loaded ("Apple could not verify"). Check where the file comes from, and then take the mark off:

```sh
gh attestation verify ~/Downloads/spool-0.1.0-macos-aarch64.tar.gz --repo BeeGass/spool
xattr -dr com.apple.quarantine ~/Applications/spool
```

## Update and remove

```sh
brew upgrade spool
```

```sh
brew services stop spool
brew uninstall spool
rm -r ~/Library/Application\ Support/spool     # also deletes your files, the settings and the log
```
