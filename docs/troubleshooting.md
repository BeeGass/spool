# When something is wrong

Look for what you see. Most of the time the app says it itself: three lines on the page tell how far the trouble is narrowed down, from the phone over the server to the printer.

**If something burns, smokes or grinds, use the printer's own switch.** A print goes on without the app, and so does its heat.

## In the app

| It says | What it is | What to do |
| --- | --- | --- |
| Can't reach your server | The phone does not get to the server. The page shows the last state with its time | Is the server on? Is the VPN on, on both? A print goes on meanwhile |
| The printer isn't answering | The server does not get to the printer | Is the printer on? Then switch its Wi-Fi off and on, on its own screen. Without the guard its address may have changed: compare it with Settings, Wi-Fi on the printer |
| The printer's Wi-Fi is off, or: The guard needs a look | A packet got past the first wall, or the rules were missing | See [below](#the-guard-needs-a-look) |
| The access code is wrong | The printer has made a new one | Read it off the printer under LAN Only, and type it on the page "Connect the printer" |
| The printer shows another certificate | It was reset or repaired. Or something else answers in its place | If you have done that, type its code again. If nobody has touched the printer, look at the Log first |
| Developer Mode is still off | The printer takes no commands | On the printer: Settings, LAN Only |
| Pause didn't work, or another key | The printer has not done it. The page shows what is true now | Press again, or go to the printer |
| The file didn't reach the printer | The copy to the stick broke off | Press Start again. If it happens every time, format the stick |
| Your server couldn't do that | The service has a problem of its own | Its [log](#on-the-server) says which |
| This app belongs to somebody else | You are logged in under another name than the owner | See [On the phone](phone.md#if-it-does-not-open) |

## The picture

| What you see | What to do |
| --- | --- |
| "No picture yet", and it stays | On the printer: Settings, LAN Only, switch on **LAN Only Liveview**. On the server: is go2rtc there? `spool` says so when it starts |
| "Last picture" with a time, and "tap for live" | Nothing is wrong. The app saves data on a mobile network, and rests after ten minutes without a touch |
| Alerts come without a picture | ffmpeg is missing on the server, or "Picture in the alert" is off, or the ntfy server takes no files |

## Files

| What you see | What to do |
| --- | --- |
| OrcaSlicer: "The key is wrong" | Copy the key once more, from Files, "Add a file". After "Make a new key" the old one is worthless |
| OrcaSlicer cannot reach the address | Its computer has to be in the VPN too, and the address needs `https://` and the port |
| "This file is for another printer" | Choose the X2D in OrcaSlicer and slice again. SPOOL refuses files for other models, because their start sequence is a different one |
| "cube.3mf isn't sliced" | Send the sliced plate and not the project. The name then ends in `.gcode.3mf` |
| "No room left on the server" | Less than 2 GB are free. Delete files or timelapses |

## The guard needs a look

A packet from the printer got further than it should, or the rules in the kernel were gone. The Wi-Fi is off and stays off, and the page says which of the two it was. If it was a packet, the second wall has stopped it and nothing left your house. If the rules were missing, nobody can say what the printer did in the ten seconds before.

1. In the app, open **Log**. It says how many packets there were and where they were going.
2. On the server, see what the watcher has written:

   ```console
   $ journalctl --unit spool-guard-watch --since -1h
   spool-guard: 3 packets got past the first wall. The printer's Wi-Fi goes off
   ```

3. Did something change the rules of the kernel at that time? Mostly it is a firewall that was started again and began with an empty table: `sudo nft list tables` has to show `inet spool_guard`. Tell that program to leave other tables alone.
4. Press **Switch the Wi-Fi on again** in the app. The rules are loaded and read back first.

If you find no reason, or it happens again, [please report it](../SECURITY.md) through the private form.

## The guard cannot be set up

`sudo spool-guard setup` says what is missing:

| It says | What to do |
| --- | --- |
| this computer has no radio for a Wi-Fi | Plug in a USB radio. It has to be able to be an access point: `iw list` shows `AP` under "Supported interface modes" |
| wlan0 is what connects this computer to its own network | Connect the computer with a cable, or plug in a second radio |
| there is more than one radio. --radio says which | `sudo spool-guard setup --country US --radio wlan1` |
| the program hostapd is missing. It is in the package hostapd | Install that package |
| this needs systemd | Alpine and others without systemd can run the console, but not the guard |

Afterwards the Wi-Fi does not appear:

| What to look at | What it means |
| --- | --- |
| `ip link show printer0` finds nothing | The computer was not restarted yet. The radio gets its name when it appears |
| `systemctl status spool-guard-watch` is not `active` | The Wi-Fi only exists while the rules are loaded and somebody watches. Its last lines say what is missing |
| `systemctl status spool-wifi` ends with an error of hostapd | The radio cannot be an access point, or not on this channel. `iw list` shows what it can |

## On the server

The service writes a line only when something is wrong, and the same line only once.

| | Is it running? | What does it say? |
| --- | --- | --- |
| Linux | `systemctl status spool` | `journalctl --unit spool --follow` |
| macOS with Homebrew | `brew services info spool` | `$(brew --prefix)/var/log/spool.log` |
| Windows | Its window is open | In that window |
| Container | `docker ps` | `docker logs --follow spool` |

| It says | What to do |
| --- | --- |
| `port 8092: Address already in use` | SPOOL runs already, or another program has the port. `port = 8093` takes another one |
| `the folder for the state, …: Permission denied` | The folder belongs to another user. As a service it is `/var/lib/spool` and belongs to `spool` |
| `there is no option --…`, or a line of the settings file | A name is misspelled. `spool --help` has all of them |
| `… is not the address of a topic` | An address for ntfy has a name behind the server: `https://ntfy.sh/a-name-nobody-guesses` |
| `alerts: the message server could not be reached` | It is tried again for a while. With the guard the console reaches only this computer, so [the ntfy server has to run there](phone.md#with-a-server-of-your-own) |
| `the camera program: …`, `making a picture: …` | go2rtc or ffmpeg has failed. The line has their own words |

Does it work at all? `spool try --port 8099` shows the app with the example, next to the real one. If that works, the trouble is between the server and the printer.

## Start over

| To forget | Do |
| --- | --- |
| The printer | Delete `printer.json` in the [state folder](reference/configuration.md#where-things-are), and restart. The app begins with "Connect the printer" |
| Whose app it is | Delete `owner`, and restart. The next login that opens the app has it |
| Everything | Stop SPOOL, delete the whole folder, start it again |

## It is something else

[Open an issue](https://github.com/BeeGass/spool/issues/new/choose) and add what the log says. If the printer did something that this page does not know, [the form for real printers](https://github.com/BeeGass/spool/issues/new?template=printer.yml) is the right one. Please leave out the access code and the serial number.
