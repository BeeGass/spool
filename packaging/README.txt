SPOOL: Secure Printer Operations, Off-Line
A private console for a Bambu Lab 3D printer: no account, no cloud, on your own hardware.

See it with a printer made of software, before you connect a real one:

    spool try --open

Then run it for real:

    spool --open

On Windows the start menu has it as SPOOL. On macOS and Linux, unpack this archive in a folder of its own and
start bin/spool, or put it into /usr/local:

    sudo tar -xzf spool-<version>-<system>.tar.gz -C /usr/local --strip-components=1

For the live picture everything is here. The pictures in the alerts need ffmpeg.

Everything else: https://github.com/BeeGass/spool
