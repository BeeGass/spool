# Install on Windows

You get the service and the app on a PC that stays on, with Windows 10 or 11 and an x64 or an ARM processor. The guard is only for Linux. So with Windows your router has to keep the printer from the internet, and [Isolation](../explanation/isolation.md#without-the-guard) says how.

## 1. Run the installer

Take `spool-0.1.1-windows-x86_64.msi` from the [latest release](https://github.com/BeeGass/spool/releases/latest), or `-aarch64` for an ARM processor, and open it. No company has signed it, so Windows warns about an unknown publisher. GitHub's own program tells you whether the file is the one that was built here:

```powershell
gh attestation verify spool-0.1.1-windows-x86_64.msi --repo BeeGass/spool
```

The Start menu then has two entries:

- **SPOOL with a printer made of software** shows the whole app with an example. Begin with this one.
- **SPOOL** is the real one. It opens a window with a few lines of text, and the app in your browser. SPOOL runs as long as that window is open.

## 2. Get pictures in the alerts

SPOOL needs ffmpeg for them. Without it the alerts come as text:

```powershell
winget install Gyan.FFmpeg
```

## 3. Let it start by itself

Press <kbd>Win</kbd>+<kbd>R</kbd>, type `shell:startup`, and put a shortcut to `C:\Program Files\SPOOL\spool.exe` into the folder that opens.

The app is at `http://127.0.0.1:8092`, and only this PC can open it. Go on with [the printer itself](../printer-setup.md) and with [the phone](../phone.md).

A PC that sleeps cannot watch over a print. The printer goes on by itself, but no alert comes. The power settings of Windows have a switch against that.

## Settings

SPOOL keeps everything in `%LOCALAPPDATA%\spool`. If there is a file `spool.conf` in that folder, it reads its settings from there when it starts:

```ini
address = https://pc.example.ts.net:8092
ntfy = https://ntfy.sh/a-name-nobody-guesses
```

[Configuration](../reference/configuration.md) lists all settings.

## Without the installer

The file `spool-0.1.1-windows-x86_64.zip` has the same in one folder that you can put anywhere:

```powershell
Expand-Archive spool-0.1.1-windows-x86_64.zip -DestinationPath .
.\spool-0.1.1-windows-x86_64\spool.exe try --open
```

## Remove

Settings, Apps, SPOOL, Uninstall. Your files, the settings and the log stay in `%LOCALAPPDATA%\spool` until you delete that folder.
