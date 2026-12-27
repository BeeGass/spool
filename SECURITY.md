# Security

SPOOL exists because a printer should not have to be trusted. A way around that is the most valuable report there is.

## Report something

Please use [the private form on GitHub](https://github.com/BeeGass/spool/security/advisories/new) and not an issue. Say what you did, what happened, and which version it was. A sketch is enough. You will get an answer within a week, and a fix is published together with an advisory that names you, if you like.

Fixes go into the newest release. Older ones do not get any.

## What counts

- The printer reaches anything but the console: the internet, the home network, or another program on the server.
- Something gets out and the app still says "Nothing got out".
- Somebody presses a key, sees the picture or reads the access code without being the owner. That includes a web page that the owner has open in another tab.
- A print starts although nobody has ticked "The bed is clear", or something is heated beyond the limits.
- A file, a message from the printer or a name of a spool makes the service or the app run something.
- The service, as its own user without rights, gets the guard to do more than its three requests.

## What is known and accepted

- Whoever is root on the server owns the console, the guard and the printer.
- Another program on the same server can send a forged login name to the port on 127.0.0.1. Run nothing there that you do not trust.
- Whoever stands at the printer can control it.
- Without the guard, SPOOL does not keep the printer from the internet. Then your router has to do that, and the app does not claim otherwise.
- The programs that fetch the picture cannot check the printer's certificate. The connections for commands and files do.

[Safety](docs/explanation/safety.md) lists what is promised and what each promise rests on, and [Isolation](docs/explanation/isolation.md) explains the guard rule by rule.

## Check what you have downloaded

Every file of a release, and the container, carries a signed statement about the commit and the workflow that made it:

```sh
gh attestation verify spool_0.1.0-1_amd64.deb --repo BeeGass/spool
gh attestation verify oci://ghcr.io/beegass/spool:0.1.0 --repo BeeGass/spool
```
