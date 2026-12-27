# Changelog

What has changed for the people who use SPOOL. The versions follow [semantic versioning](https://semver.org).

## Unreleased

## 0.1.1 -- 2026-12-26

- 2026-12-26 -- When a signal interrupts the watcher, it checks the counters at once so it can record an alarm before switching off the Wi-Fi
- 2026-12-26 -- An upload or deletion is visible in the log as soon as the service confirms it
- 2026-12-26 -- When a copy breaks off, the app shows the byte count reported by the stick. If the printer refuses a replacement, an older file of the same size cannot start in its place
- 2026-12-26 -- The page and the cool bed alert now follow the same temperature reading. After a lost connection they wait for the printer to report the temperature again
- 2026-12-26 -- Until the first picture arrives, `GET /app/still` answers with 204 and asks the browser to discard the empty response

## 0.1.0 -- 2026-12-26

- 2026-12-26 -- The console: a service for one Bambu Lab X2D in LAN Only and Developer Mode, with or without an AMS. It takes sliced files, starts, pauses and stops prints, skips single parts, loads and dries filament, sets heat, fans, light and speed, moves the head, and keeps timelapses and a log
- 2026-12-26 -- The app for the phone, with layouts for a folded, an unfolded and a half open screen, for a phone on its side, and for a computer. It works from the home screen and shows the last state without a network
- 2026-12-26 -- The live picture, passed on unchanged, and single pictures for alerts
- 2026-12-26 -- Alerts through ntfy, with a picture and a Pause key that only works for the print it was sent for
- 2026-12-26 -- Files straight from OrcaSlicer, with a key that can add files and nothing else
- 2026-12-26 -- The guard for Linux: a Wi-Fi of its own for the printer, from which nothing leads anywhere, with a second wall behind the first, a count of everything that was stopped, and an alarm that switches the Wi-Fi off
- 2026-12-26 -- `spool try` shows all of it with a printer made of software, and `spool pretend` offers that printer to other programs
- 2026-12-26 -- Settings in a file: `spool` reads `spool.conf` in its state folder when it is started without a command, which is how it starts on Windows, with Homebrew and in a container
- 2026-12-26 -- Packages for Debian, Ubuntu, Fedora, Rocky Linux, openSUSE, Arch and Alpine, a NixOS module that can also load the finished programs of a release, a Homebrew formula, installers for Windows, and a container
