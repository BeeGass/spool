# Speed and feel

A remote control feels good when it answers the finger, and bad when it answers the network. So everything a finger does is answered by the phone itself, at once. Everything the printer does is shown when it is true.

This page has the numbers, how they are measured, and how the app gets there.

## The numbers

<!-- numbers:speed -->

| What was measured | Folded | Unfolded | At most |
| --- | --: | --: | --: |
| The first visit ever, until there is a page | 237 ms | 237 ms | no limit |
| From the icon to the last known page | 272 ms | 280 ms | 300 ms |
| From the icon to the present state | 311 ms | 315 ms | 500 ms |
| From the icon to the live picture, with the camera asleep | 472 ms | 468 ms | 1000 ms |
| From the touch until the key is down | 1 frame | 1 frame | 1 frame |
| From lifting the finger to "Pausing" | 1 frame | 1 frame | 1 frame |
| Changing the tab, the slowest of ten | 27 ms | 34 ms | 50 ms |
| Opening a file, the slowest of four | 41 ms | 33 ms | 50 ms |
| From a report of the printer to the page | 15 ms | 20 ms | 100 ms |
| How far the live picture is behind | 103 ms | 75 ms | 1000 ms |
| The longest work that held the page up later | 0 ms | 0 ms | 50 ms |
| Parts of the page that have moved by themselves | none | none | none |
<!-- /numbers -->

`cargo look speed` measures them against the printer made of software, in Chrome slowed down to a quarter of its speed. For those that begin with the icon, the browser was closed before, as if Android had put the app away. Everything was measured five times, and the middle one counts. The computer was a laptop from 2021 (Apple M1 Pro), so your phone will have other numbers.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/speed-dark.svg">
  <img src="../assets/speed-light.svg" alt="A bar for each of these times, as a share of the limit that it has to stay under.">
</picture>

## How the finger is answered

- **Keys sink when they are touched**, not when they are let go. A short vibration goes with it, and a double one when a key is locked. "Keys can be felt" in Settings switches it off.
- **A key says "Pausing" only for its own press.** Its lamp is orange until the printer's report shows the result. If the way to the service is broken, that is said at once.
- **Scales can be dragged.** Heat and fans follow the finger exactly and click from step to step. The value is sent once, when the finger lets go. A drag begins only after 8 pixels to the side, so scrolling past a scale changes nothing.
- **Panels follow the finger.** A flick closes them, and letting go halfway decides by speed and place. They can be caught while they move, and their keys work while they still come up. Android's back gesture closes a panel first, then the page.
- **The picture gets larger with two fingers** or a double tap, and glides on when it is let go. A timelapse can be drawn along its scale, and the picture follows.
- **Pages change in the next frame.** The picture of a file grows into its page and back, and the page can be touched while it does. The browser's own View Transitions would do this too, but they swallow every tap until they are over.
- **Tabs change without any movement**, because that happens all the time. Each tab remembers where it was scrolled to.
- **Nothing decorates.** Only what a finger causes or a number changes moves, for 200 to 300 milliseconds. With "remove animations" in Android everything jumps.

## How it gets there

- The phone keeps the program, the styles, the fonts and the last state. The page is drawn from these before the network has answered, with the time of the last state above it.
- The state and the picture are asked for side by side, not one after the other.
- The app changes only the text or the pointer that has a new value. Nothing is drawn anew because a report arrived.
- All five tabs are always there. The open one is made first and the others one by one while nothing happens. What is hidden costs the browser nothing (`content-visibility`).
- The browser compiles a function when it is needed first, which would make the first movement stumble. So the app tries out one movement unseen while nothing happens.
- The live picture runs close behind the present. When more than a second has piled up, it plays a little faster until it has caught up.
- Only `transform` and `opacity` are animated.

## How it stays small

The program, the scripts and the styles together stay under **300,000 bytes**, compressed. `cargo pack` stops above that, so they cannot grow by accident. With fonts and icons, a phone loads some 365 KB once and keeps them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/weight-dark.svg">
  <img src="../assets/weight-light.svg" alt="What a phone loads once, by kind: the program is the largest part, then fonts, icons, styles and the rest.">
</picture>

- The app is built for size, with one codegen unit and with `--cfg erase_components`, which makes Leptos write shorter code for the parts of a page.
- It borrows from the browser what the browser has anyway: writing numbers and dates, powers and logarithms, lower case.
- Phone and service talk in a compact form that needs no parser for text.
- `pack` gives every import a name of one or two letters, drops what nobody calls, runs `wasm-opt` and `esbuild`, and puts functions that are alike next to each other, because Brotli finds repetitions better when they are close.
- The fonts hold only the characters that the app uses.

## On the server

The service has to fit next to other things on a small computer. While two phones watch, a whole hour of a print looks like this:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/memory-dark.svg">
  <img src="../assets/memory-light.svg" alt="The memory of SPOOL and of go2rtc during one hour of a print. Both lines are flat.">
</picture>

SPOOL itself needs 13 MB, and 8 MB while nobody has the app open. go2rtc, which hands on the live picture, takes up to 25 MB more, and only while somebody watches. `cargo look memory` measures it with the real program, on Linux on ARM in this case.

- The picture is handed on as it comes. Nothing is computed anew.
- What the app shows is sent as the difference to what each phone has already, about 30 bytes at a time.
- The disk is written to only when something has happened. That is kind to an SD card.

## Made for a phone that folds

| How it is held | Page size in CSS pixels | Layout |
| --- | --- | --- |
| Folded | 411 × 875 to 443 × 946 | One column, tabs along the bottom, the most used keys at the thumb |
| Unfolded | 852 × 839 to 852 × 883 | Two halves that meet at the crease. Nothing that has to be read or pressed lies on it |
| Half open on a table | 883 × 852 | The picture and the large numbers stand up, all keys lie flat |
| Folded, on its side | 994 × 443 | Only the picture, with the minutes, Light and Pause over it |

These are the sizes of a Pixel 9 Pro Fold. No layout relies on an exact number, so other phones, tablets and computers get the one that fits. Folding keeps the page, the chosen file, typed text, ticks and the scroll position, and the picture goes on without a gap.

The app follows Android's text size from 85 to 200 %. Every key and lamp has a name for a screen reader, a colour never stands alone, and a keyboard reaches everything.
