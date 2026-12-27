# On the phone

You get the app on the home screen of your phone, in full screen and from anywhere, and alerts with a picture when a print needs you.

SPOOL itself listens only on the computer that it runs on, and it has no password page. So something has to stand in front of it that lets in your own devices only and says who is asking. [Tailscale](https://tailscale.com) does both, is free for personal use, and is what this page takes. [Another program in between](#another-program-in-between) works too.

## 1. Give the app an address

Tailscale has to run on the server and on the phone, with the same account. Then, on the server:

```sh
sudo tailscale serve --bg --https=8092 http://127.0.0.1:8092
```

It prints the address, such as `https://server.example.ts.net:8092`. If HTTPS is still off in your network, it prints a link first that switches it on. On macOS and Windows leave out `sudo`.

Put this address into [the settings file](reference/configuration.md#two-ways-to-set-something), and start SPOOL again:

```ini
address = https://server.example.ts.net:8092
```

```sh
sudo systemctl restart spool      # Linux. For the others see their page under Install
```

From now on the app opens under this address and no other, also on the server itself.

**The first login that opens "Connect the printer" is the owner.** Everybody else reads "This app belongs to somebody else", also people that you have let into your network. `owner = you@example.com` settles it beforehand.

## 2. Put it on the home screen

| | |
| --- | --- |
| **Android, in Chrome** | Open the address, then the menu with the three dots, "Add to home screen", "Install" |
| **iPhone, in Safari** | Open the address, then Share, "Add to Home Screen" |

The app was made for Chrome on Android. On an iPhone nobody has tried it yet.

It opens at once and shows the last state with its time, also without a network. Then it connects. On a phone that folds, it uses both halves when it is open, and with the phone half open on a table the picture stands on the upper half and the keys lie on the lower one. Folded, a tap on "Full picture" turns the page on its side.

On mobile data the picture is a photo that is renewed every ten seconds, and a tap makes it live. An hour of live video can be more than a gigabyte.

## Alerts

The alerts go through [ntfy](https://ntfy.sh), an app and a server for messages that are both open source.

1. Install the ntfy app on the phone.
2. Think of a topic that nobody guesses, such as `printer-7hq2mzkd`, and subscribe to it in the app.
3. Put it into the settings file, and start SPOOL again:

   ```ini
   ntfy = https://ntfy.sh/printer-7hq2mzkd
   ```

4. In the app, open Log, then the gear, and press **Send a test alert**.

| Alert | When | Switch in the settings |
| --- | --- | --- |
| Paused: loose strands | The printer has paused itself. The words after the colon say why | It needs a look |
| globe-trophy stopped | The printer has given up the print | It needs a look |
| globe-trophy hasn't started | A start has failed | It needs a look |
| Have a look: … | Something is odd, and it prints on. With a Pause key | It needs a look |
| Slot 3 ran out | The print waits for filament | Filament ran out |
| globe-trophy is finished | With the time, the grams and how warm the bed still is | Print finished |
| The bed is cool | The part comes off now | Bed is cool, off at first |
| Drying is done | If you have asked for it on the drying page | |
| The printer isn't answering | For five minutes, while it was printing or hot | No answer for 5 minutes |
| The guard needs a look | A packet got further than it should. This one has the highest priority | Always on |

A tap opens the page that the alert is about. The Pause key works without opening the app, and only for the print that the alert was about: yesterday's alert cannot pause today's print. The same kind comes at most every ten minutes.

> [!NOTE]
> Whoever runs the ntfy server can read the alerts, and so can everybody who knows the topic. They say what you print and when, and carry a picture from inside the printer. "Picture in the alert" in the settings leaves the picture out. A server of your own keeps all of it at home.

### With a server of your own

This is needed **if the printer has its own Wi-Fi with the guard**, because then the console cannot reach anything on the internet. The server has to run on the same computer. In `/etc/ntfy/server.yml`:

```yaml
base-url: https://server.example.ts.net:8093
listen-http: 127.0.0.1:2586
behind-proxy: true
attachment-cache-dir: /var/cache/ntfy/attachments   # without it the alerts come without a picture
```

```sh
sudo tailscale serve --bg --https=8093 http://127.0.0.1:2586
```

```ini
# spool.conf
ntfy = http://127.0.0.1:2586/printer
```

On the phone, subscribe to the topic `printer`, tick "Use another server", and type `https://server.example.ts.net:8093`. If the server asks for a login, [`ntfy-token`](reference/configuration.md#spool) names a file with the token.

## Try it with the example

To hold the app in your hand before there is a printer, let the phone reach the example for a while. On a laptop with Tailscale:

```sh
tailscale serve --bg --https=8092 http://127.0.0.1:8092
spool try --address https://laptop.example.ts.net:8092
```

Open the address on the phone. Afterwards, take it away again:

```sh
tailscale serve --https=8092 off
```

## Another program in between

Any reverse proxy will do, on the same computer, if it does three things: it has HTTPS, it lets nobody in without a login, and it puts the name of whoever is asking into a header, in place of one that came from outside. With [Caddy](https://caddyserver.com):

```caddyfile
printer.example.com {
    basic_auth {
        you HASH
    }
    reverse_proxy 127.0.0.1:8092 {
        header_up X-Login {http.auth.user.id}
    }
}
```

```ini
# spool.conf
address = https://printer.example.com
login-header = X-Login
owner = you
```

In place of `HASH` goes the long line that `caddy hash-password` makes from your password. The Pause key in an alert does not work this way, because ntfy cannot log in.

Please do not open a port of your router for this. An app that heats something to 300° belongs in a VPN and not on the internet.

## If it does not open

| The page says | What to do |
| --- | --- |
| Only the computer that this runs on can open it | `address` is missing in the settings file, or SPOOL was not started again |
| This is not the address of the app | The address in the settings is not the one in the browser, down to the port |
| This app belongs to somebody else | You are logged in under another name than the owner. With Tailscale a device with a tag has no name at all |
| Nothing at all | Tailscale is off on one of the two devices |

[When something is wrong](troubleshooting.md) has more.
