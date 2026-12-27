# Safety: what is promised, and what each promise rests on

A 3D printer has a nozzle at 300 °C, a bed at 120 °C and motors that do not feel what is in their way. This page says what the console guarantees, what happens when something fails, and how much of that was proven, tested or only read about.

## The rules

The service enforces them, not only the app. They are in [`core`](../../crates/core), so the tests check them without a printer.

1. **Nothing starts by itself.** A print starts only when somebody presses Start print in the app. An upload from OrcaSlicer that asks to print, a restart and a connection that comes back never start or resume one.
2. **Somebody looks at the bed every time.** Start needs the tick "The bed is clear". The live picture stands right above it. The tick is gone when any print begins, when the printer has not answered for 30 seconds, and when the service restarts, because then a part may lie there that nobody has seen.
3. **Pause is immediate, the rest asks.** Pause never asks. Stop, Skip a part and Delete do, because they cannot be taken back.
4. **A press belongs to the print it was meant for.** It carries the number of the print that was on the page. If another one runs by now, nothing is sent. So yesterday's alert cannot pause today's print.
5. **A command arrives now or never.** If the printer has not taken a message within ten seconds, the connection is ended and the message with it. It cannot arrive minutes later, when it is not true any more.
6. **Nothing moves by hand during a print.** Home, the arrows, Push out, Pull back, Load and Unload are refused while a print runs or is paused.
7. **No cold filament is pushed.** That needs 180 °C in the nozzle now, not only as its target.
8. **Limits.** At most 300 °C for a nozzle, 120 °C for the bed and 65 °C for the chamber. More is refused and never sent.
9. **Heat does not stay on.** What is heated while nothing prints goes off after 30 minutes, or after 10 to 120 if you change it in Settings. It also goes off when a loading spool has been stuck for five minutes.
10. **Drying needs four things:** no print, no filament in the nozzles, the filament ends pulled out of the AMS, and a temperature that the most sensitive spool bears.

**What these rules cannot do.** Rule 9 is the server's work. If the server fails while something is hot, only the printer's own screen can switch it off. "May run out" only warns, because the weight of a spool without a chip is an estimate.

**What does not depend on the app.** A running print comes from the USB stick. It goes on without the server, without the Wi-Fi and without the phone, and the printer still pauses itself when it sees loose strands, an open door or an empty spool.

## When something fails

| What happens | What you see | What happens by itself |
| --- | --- | --- |
| The printer is off or out of reach | No answer, with the last picture and since when | A new try every 10 seconds. An alert after 5 minutes, if it was printing or hot |
| The service or the server restarts during a print | "No connection" for a moment | The print goes on. The service reads from its log when it began and how long it was paused |
| The phone has no network | No connection, with the last state and its time | Nothing. Alerts wait on the ntfy server |
| A key has no effect | "Pause didn't work", and what is true now | One complete report is asked for first |
| A start fails | The reason on the page, and an alert | A copy that broke off is deleted from the stick |
| A start takes too long and works after all | The print, as yours | If you have pressed Stop for it meanwhile, it is stopped |
| The access code has changed | Connect the printer, "The access code is wrong" | One try a minute, so that the printer does not lock itself |
| The printer shows another certificate | Connect the printer, "The printer shows another certificate" | Nothing more is sent, not even the access code |
| The stick is missing, faulty or full | Start is locked and says why | Nothing |
| The power was out | Needs a look | A print is never resumed by itself |
| No room is left on the server | "No room left on the server" | Files are only taken while more than 2 GB are free |
| The rules are missing, or a packet got past the first wall | The guard needs a look | The Wi-Fi goes off within ten seconds, with an alert |
| The watcher stops | Nothing new for some seconds | The Wi-Fi goes down with it and comes back with it |
| Two phones are open at once | Both show the same | Each press is checked against the present state |

## What was proven, and what that changed

The parts that are easy to get wrong are the ones in which several things happen at once: a press, a lost connection, a killed program, a power cut. No test tries every order. So five of them are described as models in [TLA+](../../models/README.md), and the model checker goes through all orders, up to 104,070 states for one model. What holds for every packet and every number is proven in Lean. Each rule was also switched off once, and each time a promise broke. That is how the rules that are not needed were found and dropped.

This was done when the program was finished and had passed all its tests. **It found sixteen faults**, and all of them are mended:

| | Fault | What could have happened |
| --- | --- | --- |
| 1 | The tick on the bed survived a lost connection | Somebody prints at the printer's own screen meanwhile, and the next print begins on top of that part |
| 2 | The locks were checked before the file was copied, and not again after it | The tick goes away during the copy, and the print begins all the same |
| 3 | A message could wait in a dead connection | A start arrives minutes after the app has said that it failed |
| 4 | A start that worked late counted as somebody else's print | Stop was pressed for it, and it prints all the same |
| 5 | The tick was gone although a start had failed before anything reached the printer | Somebody has to look again for nothing |
| 6 | Heat stayed on while a spool was stuck | A hot nozzle for hours |
| 7 | An alarm could get lost while new rules were loaded | A packet got past, and nobody hears of it |
| 8 | What was caught in the last ten seconds before a shutdown was forgotten | The same |
| 9 | Switching the Wi-Fi on without an alarm set the counters back | A console that somebody has taken over could hide what it did |
| 10 | A Wi-Fi that was just starting did not count as running | The alarm leaves it alone, and a moment later it is on |
| 11 | The end of an alarm was not flushed to the disk | It is back after a power cut |
| 12 | Two steps of pinning a printer were in the wrong order | The helper is killed in between, and any device can still join |
| 13 | The counts could be too low after new rules were loaded | Fewer tries on the Log page than there were |
| 14 | A list whose fetch had failed was never asked for again | A new file does not appear until something else changes |
| 15 | A second window never got a new list | The same |
| 16 | A start that failed while nobody looked was shown nowhere | You believe that it prints |

**What this does not say.** The plan is proven, not the program. A model has one printer, one print and one part, and a proof speaks about rules as they are written down in Lean. Tests tie the two to the program: the real rules meet real packets, and the program is run against a printer made of software that can be told to do nearly everything wrong.

Two limits are known and accepted. A packet that gets past in the few hundredths of a second between the last look and new rules is still stopped, but nobody hears of it. And a power cut takes along what was counted since the last look, ten seconds at most.

## What was tested, and with what

| | With | On every change |
| --- | --- | --- |
| Rules, locks, commands, texts, sliced files | More than 500 tests, some with random input | Yes, on Linux, macOS and Windows |
| The service | A printer made of software with the three encrypted services of a real one, and its habits and faults | Yes |
| Every page | Chrome, on six screens, in both looks: nothing cut off, nothing on the crease, contrast of at least 4.5 : 1, nothing smaller than 44 pixels | Yes |
| Fingers | 20 plays, folded and unfolded | Yes |
| The guard | Four virtual machines and real packets, also with forged senders and with the first wall broken on purpose | Yes |
| Its Wi-Fi | hostapd with simulated radios | Yes |
| The packages | Installed and started once on each system | Yes |
| **A real printer, radio and phone** | **Nobody has tried it yet** | |

## What only a real printer can show

Everything about the printer was read in public sources. [Tell how yours behaves](https://github.com/BeeGass/spool/issues/new?template=printer.yml), it is the most useful thing that you can do for this project. These points are the least certain:

- Whether it answers without ever having had the internet.
- Whether each command of [the protocol](../reference/printer-protocol.md) does what is written there, above all resuming after a message and drying.
- Whether the picture comes on port 322. One report names another port.
- How long it keeps a file connection that broke.
- Whether it switches heat off by itself after some time.

So stay with it for the first prints, and keep the printer's own switch in reach.
