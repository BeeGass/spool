# Isolation: how the printer is kept in

SPOOL does not ask you to trust the printer. On Linux it can put the printer into a Wi-Fi of its own, from which nothing leads anywhere, and count everything that the printer tries. This page explains how that works and what it rests on. [Give the printer its own Wi-Fi](../install/linux.md#3-give-the-printer-its-own-wi-fi) says how to switch it on.

```mermaid
flowchart LR
  subgraph server[Your server]
    console["Console<br/>no rights"]
    guard["Guard<br/>rules in the kernel,<br/>a watcher, a helper"]
    radio["Wi-Fi printer-only<br/>one member"]
  end
  phone["Phone"] -- "HTTPS over your VPN" --> console
  slicer["OrcaSlicer"] -- "sliced files" --> console
  console -- "commands, files, picture" --> radio
  radio <--> printer["Printer"]
  printer -. "everything else:<br/>dropped and counted" .-x net["Home network, internet"]
  guard --- radio
```

The words on this page: the **server** is the computer that SPOOL runs on. The **console** is the service that talks to the printer and serves the app. The **guard** is a second, small program that runs as root. It loads rules into the kernel, its **watcher** reads what they have counted, and its **helper** does the three things that the console may ask of root.

## A network with one member

The guard takes over a radio that nothing else uses, calls it `printer0`, and lets hostapd make a Wi-Fi on it.

- **The password** is made on the server and shown in the app, once you connect the printer. It has 20 random letters without `l`, `i` and `o`, which look like others on a small screen. That is $20 \cdot \log_2 23 \approx 90$ bits.
- **Only the printer may join.** When you press Finish on the page "Connect the printer", its hardware address is pinned. Another device with the right password does not get in after that. For this hostapd has to check the password itself, and not the chip of the radio, which knows one password for everybody. Some versions of the driver files for a Raspberry Pi would leave it to the chip, so the setup switches that off.
- **The network has four addresses**, a `/30`. The server is the first, the printer the second. The printer gets its address and nothing more: no router, no name server, no time server. So it does not even know a way out.
- **The server answers for this one address only** (`arp_ignore`), so the printer cannot find the server's addresses in your other networks by asking for each.

WPA2 is used and not WPA3, because the driver of the Raspberry Pi's radio has open crash reports with WPA3. The long password makes up for it.

## Two walls

The rules are in [`crates/guard/files/rules.nft`](../../crates/guard/files/rules.nft), in a table of their own next to your firewall. `spool-guard rules` prints them with your addresses filled in. A packet from the printer meets them in this order:

| Wall | Where | What it lets through | What happens to the rest |
| --- | --- | --- | --- |
| First | The moment a packet arrives, before anything else looks at it | Answers in conversations that the console began, under the printer's own address, and the question for its own address | Remembered, counted by where it was going, dropped |
| Second | In the three places where a packet can go from there: into the server, through it, and out of it | The same | Counted as "got past", dropped, and **the Wi-Fi goes off** |

The second wall only ever sees a packet if the first one is broken. That is why a single one is enough for the alarm.

A few details that matter:

- **The printer can answer and never begin.** Linux remembers every conversation and who began it. Only packets in the direction of an answer pass.
- **A forged sender does not count as an answer.** Otherwise the printer could speak in place of somebody else.
- **Every port of the server is closed to it**, SSH and web pages included, under each of the server's addresses.
- **It holds even with forwarding switched on**, for containers for example, and when senders are rewritten on the way.
- **No other program and no other device can talk to the printer.** Only the user that the console runs as may open a connection to it, and only to the three ports for commands, files and the picture.
- **IPv6 is covered too.**

## The console cannot get out either

The console reads what the printer sends. So it would be the way out that a manipulated printer would try. That is why it is locked in as well:

- It runs as a user without any rights, in a unit that systemd rates 2.8 on its scale from 0 (closed) to 10 (open).
- The rules let it reach the printer and programs on the server itself, and nothing else. The unit sets the same limit a second time, which also holds without the rules.
- It cannot look up names. A question for a name is a message to the internet in the end.

So with the guard, the alerts need an ntfy server on the same machine. It is the one thing that you give up, see [Alerts](../phone.md#alerts).

## Somebody has to look

Rules that nobody watches can fail without anybody noticing. So the Wi-Fi only exists while the rules are loaded **and** the watcher runs:

1. `spool-guard.service` loads the rules when the computer starts, before any network is there. A new version is loaded in one step, so there is never a moment without rules.
2. `spool-guard-watch.service` reads the table every ten seconds and tells the console what was counted.
3. `spool-wifi.service` makes the Wi-Fi. It is bound to the watcher: if that ends, the Wi-Fi goes down with it and comes back with it.

If a signal interrupts the watcher's wait, it checks the counters straight away. If a wall has let something through, or the rules are missing, the watcher writes that down on the disk first and then switches the Wi-Fi off. The app opens the page "The guard needs a look", and an alert with the highest priority goes out. The Wi-Fi stays off, also after a restart, until you press "Switch the Wi-Fi on again". A running print goes on: it comes from the USB stick.

Before other rules are loaded, and once more when the computer goes off, the guard looks at the counters. So what was caught in the last seconds is not forgotten.

## What the numbers mean

The Log page shows them, and `/run/spool-guard/now.json` has them for your own programs.

| In the app | Counter | What it is |
| --- | --- | --- |
| **Nothing got out** | `got_past` | The large number. What the second wall had to stop |
| Looking for devices nearby | `tried_nearby` | Calls to everybody in the network, which only the server hears |
| Asking for the time | `tried_time` | The same, for the time |
| Your home network | `tried_home` | A private address, or the server itself |
| The internet | `tried_internet` | Any other address |

Without a router the printer usually does not even try the internet. So a 0 there does not mean that it never wanted to. The page says "stopped" and not "never tried".

Two more counters are not in the app. `service_out` rises when the console wanted to go somewhere it may not, and `strangers` when another program on the server tried to reach the printer. The first makes the watcher end with an error, so that you hear of it.

## What the console may ask of root

The console has no rights, so it asks by creating an empty file in `/run/spool/ask`. A unit waits for three names and for nothing else, and starts the helper:

| File | What happens | Refused when |
| --- | --- | --- |
| `open` | For 15 minutes another device that knows the password may join | A printer is connected, or the alarm is on |
| `pin` | From now on only the device that is connected at this moment may join | None or more than one is connected |
| `on` | After an alarm: loads the rules, reads them back, ends the alarm, starts the Wi-Fi | The rules are not there afterwards |

The files carry no data, and nothing in that folder is ever opened. Without an alarm, `on` leaves the rules and the counters alone, so a console that somebody has taken over cannot make them forget anything.

## If the printer insists on the internet once

The manual says that the account and the Wi-Fi can be skipped at the first start. One owner of an X2D [reports](https://robig.net/blog/posts/connect-to-bambulab-x2d-on-lan-only-mode/) that it did not answer other programs until it had been online once. So first try without. If it never answers on port 8883:

1. Switch on the hotspot of your phone, with any VPN on the phone off. Join the printer to it for ten minutes, without an account and with LAN Only on.
2. Delete the hotspot on the printer's screen and join `printer-only` again.

The maker then learns the serial number, that this printer exists, a mobile network address and the time. It does not learn the address of your house and sees nothing of your home network. **Never use your home Wi-Fi for this.**

## If the printer is out of reach of the server

In this order: move the server, which needs power and a network cable and nothing else. Or run SPOOL on a small computer near the printer, a Raspberry Pi for example. Or use the router that is there already, as below.

## Without the guard

SPOOL also runs on Windows, on macOS, in a container, and on Linux without the guard. The printer is then a device in your network like any other, and **your router has to keep it from the internet**. The app does not claim anything else: in place of the count it says that it does not know.

- Give the printer a fixed address in the router and block that address from the internet.
- Better: put it into a guest network or a network of its own that cannot reach the others, and let only the server in, on the ports 8883, 990, 322 and 50000 to 50100.
- LAN Only on the printer is a switch in the printer's own software. It is good to have it on, and it is not a wall.

## How this was checked

[Safety](safety.md#what-was-proven-and-what-that-changed) has the details. In short: the rules are modelled in [Lean](../../models/Walls.lean), where it is proven for every possible packet that nothing gets past them and that a hole in the first wall is found. The alarm, the fifteen minutes for a new device and the counts are modelled in [TLA+](../../models/README.md), with programs that are killed at any step. The rules themselves are tested with real packets in virtual machines, and the whole path with simulated radios. **None of it has met a real printer yet.**
