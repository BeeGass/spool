# Set up the printer

You take a new printer, or one that was used with an account before, and connect it to SPOOL without an account and without the internet. It takes about half an hour, and most of that is the printer calibrating itself.

SPOOL has to run already: [Linux](install/linux.md), [macOS](install/macos.md), [Windows](install/windows.md), [NixOS](install/nixos.md) or a [container](install/container.md).

**Which printers:** SPOOL was written for the X2D, with an AMS 2 Pro on the left nozzle or without one. It refuses files that were sliced for another model.

> [!IMPORTANT]
> Three things undo all of this: the password of your home Wi-Fi typed into a printer that should have its own, an account on the printer, and the maker's app or slicer connected to it. If the printer has its own Wi-Fi, it never needs any of them.

## 1. Find its place

Skip this if the printer will be in your home network.

The printer calibrates itself at its first start and should not be moved afterwards. So first see whether the Wi-Fi of the server reaches that far. If the guard runs already, look for the network `printer-only` with your phone, at the place where the printer will stand. Better than −65 dBm is good, and any app that shows Wi-Fi signals tells you.

If it is too weak, [Isolation](explanation/isolation.md#if-the-printer-is-out-of-reach-of-the-server) says what else you can do.

## 2. At the printer

1. Take off the transport locks, as its manual shows. Connect the AMS 2 Pro to the **upper** inlet of the filament buffer, which leads to the left nozzle. Put a USB stick in.
2. Switch it on and choose the language and the time zone. When it asks for a Wi-Fi, **skip** it. When it asks for an account, **skip** it. It calibrates itself now.
3. Settings, LAN Only: switch on **LAN Only**, then **Developer Mode**, then **LAN Only Liveview**.
4. USB Storage: format the stick, unless it is FAT32 or exFAT already. Settings, Print Options: switch on **Store Sent Files on External Storage**.
5. Settings, Wi-Fi: choose **printer-only** and type the password that the app shows on its first page. Without the guard, choose the network that you have made for the printer in your router, and note its address.

If the switches of step 3 cannot be reached before the printer is in a Wi-Fi, do step 5 first.

A printer that had an account before: log out of it on its screen, make it forget your home Wi-Fi, and go on with step 3.

## 3. In the app

Open the app. It begins with "Connect the printer".

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/connect-dark.webp">
  <img src="assets/connect-light.webp" width="560" alt="The page Connect the printer: five lines that turn green, and below them the access code and the serial number">
</picture>

1. Type the access code. It stands on the printer under LAN Only.
2. Type the serial number. It stands under Device.
3. Without the guard, type its address too. It stands under Wi-Fi.

Each of the five lines turns green by itself as soon as it is done, and the picture of the camera appears. If a line stays grey or turns red, it says what is missing. Then press **Finish**.

What happens in that moment: SPOOL remembers the printer's certificate and talks to no other from then on. With the guard, only this one printer may join the Wi-Fi from now on, even if somebody else knows the password.

## 4. In OrcaSlicer

1. Choose the printer X2D. In its connection settings, tick **Use 3rd-party print host** and choose **OctoPrint**.
2. In the app, open Files, then "Add a file". Copy the address and the key from there into OrcaSlicer, and press **Test**.
3. Slice something small and press **Upload**.

The file is at the top of your files a moment later. It never starts by itself, even if OrcaSlicer asks for that.

If OrcaSlicer runs on another computer than SPOOL, that computer has to reach the app's address. With a VPN such as Tailscale it does as soon as it is a member.

## 5. The first print

1. Open the file, look at the bed in the picture above, and tick **The bed is clear**.
2. Press **Start print**.
3. In Settings, send a test alert, if you have set them up. [On the phone](phone.md#alerts) says how.
4. After an hour, look at the Log. With the guard, the large number has to be 0.

## If it never answers

One owner of an X2D reports that it did not answer over the network until it had been online once. If the first line stays grey although the printer has joined, [Isolation](explanation/isolation.md#if-the-printer-insists-on-the-internet-once) describes a way over the hotspot of your phone, which shows the maker as little as possible. **Never use your home Wi-Fi for it.**

[When something is wrong](troubleshooting.md) has everything else.
