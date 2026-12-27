# Architecture

What SPOOL is made of, how a press gets to the printer, and why it is built this way.

## The parts

```mermaid
flowchart TB
  subgraph phone[Phone or computer]
    app["App<br/>Rust, compiled for the browser"]
    sw["Service worker<br/>keeps the app and the last state"]
  end
  subgraph server[Your server]
    service["Service <code>spool</code><br/>state, locks, files, log, alerts"]
    go2rtc["go2rtc<br/>only while somebody watches"]
    guard["Guard <code>spool-guard</code><br/>root, Linux only"]
  end
  ntfy["ntfy"]
  orca["OrcaSlicer"]
  printer["Printer"]
  app <-- "state and picture: two WebSockets<br/>presses and files: HTTP" --> service
  sw --- app
  orca -- "as to an OctoPrint" --> service
  service <-- "MQTT 8883" --> printer
  service -- "FTPS 990" --> printer
  printer -- "RTSP 322" --> go2rtc --> service
  service --> ntfy --> phone
  guard -. "what was stopped" .-> service
```

Everything is one Cargo workspace:

| Crate | What it is |
| --- | --- |
| [`core`](../../crates/core) | The state, how reports are merged, which page is shown, the locks, the commands, sliced files, every sentence that depends on the printer. It has no network and no clock of its own |
| [`server`](../../crates/server) | The service: MQTT, FTPS, camera, web server, files, log, alerts |
| [`cli`](../../crates/cli) | The program `spool`: options, settings files, and the three ways to run it |
| [`app`](../../crates/app) | The pages, with [Leptos](https://leptos.dev), compiled to WebAssembly |
| [`guard`](../../crates/guard) | The program `spool-guard`, see [Isolation](isolation.md) |
| [`pretend`](../../crates/pretend) | A printer made of software, with the habits and the faults of a real one |
| [`demo`](../../crates/demo) | The console, that printer and one example evening, put together |
| [`pack`](../../crates/pack) | Makes one small folder of the app, its styles, icons and fonts |
| [`look`](../../crates/look) | Checks the pages in Chrome, uses them with fingers and measures them |

`core` is shared by the service and the app. So the two read the same types and cannot disagree about a field, a lock or a sentence.

## The way of a press

You touch Pause.

1. The key sinks in the next frame and changes to "Pausing" when you let go. The app sends "pause, print 41" to the service. 41 is the number of the print that is on the page.
2. The service checks whether print 41 is still the one that runs, and whether this key is locked in the present state. If so, it answers with the reason, and nothing goes to the printer.
3. It sends the command to the printer.
4. The printer stops its head and says so in its next report. **Only this changes the state**, and the page turns to "Paused".
5. If no report says so within 20 seconds, the service asks for a complete one. If that still says that it prints, the page says "Pause didn't work. The printer is still printing. Press it again."

So the app never says something about the printer that the printer has not said itself. A lost message, an old page and a second phone cannot break this, because the service decides and knows which print was meant.

## The way of a report

The printer sends what has changed. The service merges it into its state, works out what the app shows, and sends that to every open app, the first change at once and the next ones at most twice a second. From the difference between the old and the new state it also derives the events for the log and the alerts.

The state that an app gets has 24 parts. At first it gets all of them, and after that one bit for each part and the parts whose bit is set. While a print runs that is some 30 bytes at a time.

## Which page is shown

The Print tab shows one of ten pages. The service decides which, and the first line that fits counts:

| | Page | When |
| --- | --- | --- |
| 1 | The guard needs a look | The guard has switched the Wi-Fi off |
| 2 | No answer | Nothing from the printer for 30 seconds |
| 3 | Filament ran out | It has paused because of that |
| 4 | Paused | By hand |
| 5 | Needs a look | It has paused itself for any other reason |
| 6 | Getting ready | The file is being copied, or the first layer has not begun |
| 7 | Printing | |
| 8 | Stopped | Until the bed is cool |
| 9 | Finished | Until the bed is cool |
| 10 | Nothing printing | Anything else |

"No connection" is not in this list, because only the phone can notice that.

## Between phone and service

Both sides always come from the same build. So what goes between them is in the compact form of [postcard](https://docs.rs/postcard), without names of fields. It is about a quarter of the size of JSON, and the code that reads it is much smaller, which matters for the first load. The build makes a hash of all files of `core`, and it stands in the content type of every request. An app that finds another version on the service loads itself anew.

JSON stays where somebody else reads or writes it: the printer, the guard, OrcaSlicer, ntfy, and the service's own files. [The HTTP API](../reference/http-api.md) has all addresses.

## The picture

The printer sends H.264, as far as it is known, and H.265 works as well. [go2rtc](https://github.com/AlexxIT/go2rtc) hands it on without computing anything new, and a WebSocket at the app's own address carries it to an ordinary video element. So a Raspberry Pi is enough, there is one address and one login, and no port is opened besides. WebRTC would be a little faster, but it opens ports of its own and asks servers outside for help.

go2rtc runs only while somebody watches. Single pictures for the alerts are made by ffmpeg, which runs for a moment and ends.

## What is kept, and where

The service keeps its state in memory and few things on the disk, because a small computer often has an SD card. [Configuration](../reference/configuration.md#what-is-kept) lists every file. After a restart it asks the printer for a complete report and reads from its log when the print began.

## Why it is like this

| Decision | Instead of | Why |
| --- | --- | --- |
| A web app | An Android app | Nothing to sign and no second program to update. Chrome tells an installed page how the phone is folded and where the crease is |
| The rules run in the service | In the phone | They hold for every device, and alerts work while the phone sleeps |
| Whoever slices is OrcaSlicer | A slicer of its own | It already has a setting for a print server that is not the maker's |
| A person ticks "The bed is clear" | A camera program that decides it | It could be wrong once, and once is enough |
| Two walls and a watcher | One good set of rules | One mistake must not be enough, and it has to be noticed |
| Everything in Rust, once for both sides | One language for the phone and one for the server | One set of types, locks and sentences |

Home Assistant and other consoles for these printers exist and are good. They do more things for more devices. SPOOL does one thing: one printer, one owner, one phone, and a printer that you do not have to trust.

## What it does not do

It does not slice, it does not run several printers, and it has no accounts for several people. It cannot protect the printer from somebody who stands in front of it.
