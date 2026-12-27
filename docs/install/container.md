# Run it in a container

You get the service in a small image for `amd64` and `arm64`. The guard is not in it, because the rules for the network have to belong to the system itself. So your router has to keep the printer from the internet, and [Isolation](../explanation/isolation.md#without-the-guard) says how.

## Look at it first

```sh
docker run --rm --interactive --tty --network host ghcr.io/beegass/spool try
```

The app with a printer made of software is at `http://127.0.0.1:8092`, until you press <kbd>Ctrl</kbd>+<kbd>C</kbd>.

## Run it

```sh
docker run --detach --name spool --restart unless-stopped \
  --network host \
  --read-only --tmpfs /run/spool:uid=100,mode=0700 \
  --volume spool:/var/lib/spool \
  ghcr.io/beegass/spool
```

Or as `compose.yaml`:

```yaml
services:
  spool:
    image: ghcr.io/beegass/spool
    network_mode: host
    read_only: true
    restart: unless-stopped
    tmpfs:
      - /run/spool:uid=100,mode=0700
    volumes:
      - spool:/var/lib/spool

volumes:
  spool:
```

The app is at `http://127.0.0.1:8092`, and only this computer can open it. Go on with [the printer itself](../printer-setup.md) and with [the phone](../phone.md).

Why `--network host`: SPOOL listens only on `127.0.0.1`, on purpose, because it lets in whoever reaches that port. In a network of its own the container would keep the port to itself, and `--publish` could not change that. Docker Desktop on macOS and Windows has a switch for host networking in its settings, but [Homebrew](macos.md) and the [installer](windows.md) are the easier way there.

## Settings

Add them behind the image, with the names from [Configuration](../reference/configuration.md), or put a file `spool.conf` into the volume:

```ini
address = https://server.example.ts.net:8092
ntfy = https://ntfy.sh/a-name-nobody-guesses
```

```sh
docker cp spool.conf spool:/var/lib/spool/spool.conf
docker restart spool
```

## Update and remove

```sh
docker pull ghcr.io/beegass/spool
docker rm --force spool      # then run it again as above. The volume keeps everything
```

```sh
docker volume rm spool       # also deletes your files, the settings and the log
```

## Check the image

Every image has a signed statement about the commit and the workflow that made it:

```sh
gh attestation verify oci://ghcr.io/beegass/spool:latest --repo BeeGass/spool
```
