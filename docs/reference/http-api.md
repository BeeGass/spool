# The HTTP API

What the service answers, for whoever writes another client or wants to know what is open. The table at the top of [`crates/core/src/api.rs`](../../crates/core/src/api.rs) is what both sides are compiled from.

The API is not stable between versions. The app and the service always come from the same build.

## Who gets in

The service listens on `127.0.0.1` and nowhere else. A request has to pass these in order:

| What is checked | Otherwise |
| --- | --- |
| The host name is the one of `--address`, or `127.0.0.1`, `localhost` or `[::1]` | 421. A web page elsewhere could give itself another name that leads here |
| Without `--address`: nothing says that the request was passed on for somebody else | 403 "Only the computer that this runs on can open it. The option --address lets other devices in." |
| With it: the login header names the owner. Until a printer is connected, whoever opens the app first becomes the owner | 403 "This app belongs to somebody else" |
| Every request that changes something has the header `X-Printer: 1`, and no WebSocket comes from another page | 403. A web page that is open in another tab cannot send that |

`/health` and the two addresses for OrcaSlicer are exceptions, see below.

The pages come with a content security policy that allows nothing from elsewhere, and nobody can show them inside another page.

## Addresses

Types are those in `core`. Bodies are in the form of [postcard](https://docs.rs/postcard), with the content type `application/x-printer; version=<hash>`. A body of another version is answered with 415.

| Address | Takes | Gives |
| --- | --- | --- |
| `GET /health` | | 200 while the service works, also when the printer is off. Without a login |
| `GET /app/live` | WebSocket. Any text is answered with an empty message at once | The version as a text, the whole `View`, then its changed parts. An empty message at least every 5 seconds |
| `POST /app/do` | `Press` | 202 `Accepted`, or 409 with the `Lock`. Whether it worked is part of the next `View` |
| `POST /app/pause/<number>` | | The same for the key in an alert. The number is that of the print |
| `GET /app/camera` | WebSocket | A text with the kind of stream, then fragments of MP4 |
| `GET /app/still` | `?fresh=1` for one that is at most 8 seconds old | The last single picture, JPEG, with its time in the header `X-Taken`. Until the first picture arrives the answer is 204 with `Cache-Control: no-store` |
| `GET /app/files` | | All files, the newest first |
| `POST /app/files?name=<name>` | The file itself | 201 with the list, or 422 with why it was refused |
| `GET`, `DELETE /app/files/<id>` | | One file |
| `GET /app/files/<id>/plate.png`, `/above.png`, `/parts` | | Its picture, the one from above, and the outlines of its parts |
| `GET /app/timelapses` | | All videos, the newest first |
| `GET`, `DELETE /app/timelapses/<name>`, `GET …/picture` | `Range` works | MP4, and a small JPEG |
| `GET /app/log?before=<ms>` | | 200 events at most, the newest first |
| `GET /app/guard` | | What was stopped, for each hour, and the latest tries |
| `GET`, `PUT /app/settings` | `Settings` | The switches, and facts about the printer |
| `GET`, `POST /app/first-start`, `POST …/finish` | Access code, serial number, address | The five lines of "Connect the printer" |
| `GET`, `POST /app/key` | | The address and the key for OrcaSlicer. `POST` makes a new key |

An `<id>` is made from the content of the file and the number of the plate. So a file that is sent twice stays one entry. When an upload or deletion succeeds, the next request for the log already includes the change.

## For OrcaSlicer

OrcaSlicer sends files to anything that behaves like OctoPrint. Two addresses do, just enough:

| Address | Takes | Gives |
| --- | --- | --- |
| `GET /api/version` | | `{"api":"0.1","server":"1.10.0","text":"OctoPrint 1.10.0"}` |
| `POST /api/files/local` | A form with `file`, and `plateindex` if there are several | 201, or the reason in words, which OrcaSlicer shows |

They need the header `X-Api-Key` with the key from the page "Add a file". That key can add files and nothing else. `print=true` in the form is ignored: whoever wants to print looks at the bed first.

This is also the way for a script of your own:

```sh
curl --fail --header "X-Api-Key: $KEY" --form file=@hinge-bracket.gcode.3mf http://127.0.0.1:8092/api/files/local
```

```json
{"done":true,"files":{"local":{"name":"hinge-bracket.gcode.3mf","origin":"local"}}}
```

## The guard

The guard writes `/run/spool-guard/now.json` every ten seconds, readable for everybody on the server. It is JSON with the counters since the rules were loaded, the latest tries, and whether the Wi-Fi is on. [Isolation](../explanation/isolation.md#what-the-numbers-mean) says what each counter means.
