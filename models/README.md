# What the design rests on

Five models in TLA+ and two files of proofs in Lean. They found sixteen faults in a program that had passed all its tests. [What was proven, and what that changed](../docs/explanation/safety.md#what-was-proven-and-what-that-changed) lists them.

A **model** describes the steps of one part, for example the way from a press on Start to a print. The model checker goes through every order in which the steps can happen, with lost messages, power cuts and ended programs in between, and looks for one that breaks a claim. It does that for a small case, for example one print and one part on the bed. A **proof** says something for every case there is, for example for every packet that can be sent.

Every rule in a model can be switched off. If nothing breaks without it, the design does not need it. That is how each rule below earned its place, and how three others were dropped.

```sh
models/check.sh      # everything, two at a time, about two minutes
models/check.sh 4    # four at a time
```

It needs `tlc` and `lean`. `nix develop .#models` has both.

In these files, the **server** is the computer that the printer's own Wi-Fi comes from. The **console** runs on it and serves the app. The **guard** runs next to it as root: rules in the kernel stop the printer's packets, the **watcher** reads what they have counted, and the **helper** does the three things that the console may ask for.

## `Start.tla`: from the tick to the print

"The bed is clear" is ticked by hand, because the printer cannot see its bed. The app can start a print, and so can somebody at the printer's own screen. Connections break and come back, and the console can start again. The claims: no print that the app has started ever begins on top of a part (`NeverOnPart`). When the app has said that a start did not work, the printer does not hear of it afterwards (`SaidIsTrue`). A print that was called off before it began does not go on as if nothing had happened (`StopCounts`).

| Rule | What happens without it |
| --- | --- |
| `GoneWithPrint`: the tick goes when a print is seen to begin, whoever started it | It is still there after that print, and the next one begins on top of the part |
| `GoneWithSilence`: it goes when the printer has not answered for 30 seconds | Somebody prints at the printer while the connection is down, and the app knows nothing of the part |
| `GoneWithRestart`: it goes when the console stops | The same, while the console is away |
| `NotDuringPrint`: nobody can set it during a print | It is set too early, and the part comes after it |
| `LookAgain`: it is looked at once more when the file has been copied, right before the printer is told | It went away during the copy, and the print begins all the same |
| `SoonOrNever`: a message that does not arrive within ten seconds ends the connection | It arrives minutes later, when the bed is not clear any more |
| `CutOff`: a connection that ends takes along what it has not delivered | The app says that a start did not work, and then the printer begins |
| `KnowLate`: a start that took too long is still known when it does work | Somebody has pressed Stop for it, and it prints all the same |

One number goes in as an assumption: a print that is stopped within its first 45 seconds leaves nothing on the bed. With 30 seconds instead, `NeverOnPart` breaks.

## `Guard.tla`: the alarm

The second wall in the kernel only ever catches a packet if the first one is broken. Then the watcher writes an alarm and switches the Wi-Fi off, and it stays off until somebody presses "Switch the Wi-Fi on again". A deployment, which is an update of the software, can load other rules at any time, and that sets the counters back to zero. Any program can be killed at any step. The claims: whatever was caught, somebody hears of it (`NothingForgotten`). After an alarm the Wi-Fi does not come back by itself (`StaysOff`), and it goes off with the very look that finds the reason (`OffAtOnce`). It never runs without a watcher that has looked at least once (`SomebodyLooks`). An alarm that is over does not come again (`NoFalseAlarm`), and none ends without rules (`NeverWithoutRules`).

| Rule | What happens without it |
| --- | --- |
| `AlarmFirst`: the alarm is written first, and then the Wi-Fi goes off | The watcher is killed in between, and the Wi-Fi starts again |
| `Flush`: the alarm is on the disk before anything else happens | A power cut takes it, and the Wi-Fi starts again |
| `KeepsOff`: the Wi-Fi does not start while there is an alarm | It comes back with the next restart |
| `Bound`: it ends when the watcher ends | It runs, and nobody looks |
| `FirstLook`: it starts only after the watcher's first look | The same, right after a start |
| `StartingCounts`: a Wi-Fi that is just starting is switched off like one that runs | The alarm finds it "not running", and a moment later it runs |
| `OnlyInAlarm`: without an alarm, "switch on" leaves the rules alone | A console that somebody has taken over could set the counters back to zero before anybody reads them |
| `ReadBack`: the alarm ends only if the rules are there afterwards | It ends without any |
| `FlushEnd`: the disk knows that the alarm is over before anybody is told | After a power cut it is back |
| `OneAtATime`: a look and the end of an alarm exclude each other | The watcher raises the alarm again with what it has read just before |
| `LookFirst`: a deployment looks at the counters before it loads other rules | What was caught in the last ten seconds is forgotten |
| `LastLook`: a shutdown looks once more after the Wi-Fi has gone off | The same |

## `Window.tla`: fifteen minutes for a new device

Only the printer may join its Wi-Fi. For another one, the helper opens the list of devices for fifteen minutes, and another press pins the device that has come. hostapd, the program that makes the Wi-Fi, reads that list when it starts and when it is told to, and otherwise goes by its memory. The claims: it always comes back to a list that is closed unless the time is running, and hostapd goes by that list (`Closed`). What the app has answered holds until the next press (`PinnedIsPinned`, `OpenIsOpen`). There is always somebody who may join (`SomebodyMay`).

| Rule | What happens without it |
| --- | --- |
| `MarkFirst`: before a printer is pinned, the time is marked as over | The helper is killed after it has written the list. hostapd still lets any device in, and nobody notices |
| `ForgetLast`: the mark goes only after hostapd has heard of the new list | The same, a step later |
| `GoesOn`: the watcher finishes whatever has such a mark, also if the list is closed already | The same |
| `NoMarkEnds`: a list that is open without a mark gets closed as well | A restart of the server takes the mark, and the list stays open |
| `TellAnyway`: hostapd is told in any case, not only if it was running when the look began | It was just starting with the open list, and keeps it |
| `OneAtATime`: the helper and the watcher exclude each other | The watcher closes a list that was opened a moment ago |
| `NotNobody`: before the first printer is pinned, the watcher leaves the list alone | Nobody can join any more |

## `Heat.tla`: heat that nobody needs

A nozzle or the bed can be heated from the app and at the printer's own screen, and the printer heats by itself to change a filament. If nothing prints, the console switches the heat off after a while. The claims: heat never stays on for good, unless somebody keeps pressing or a filament is on its way (`GoesOff`). It does not go off before its time (`NotEarly`), and not in the middle of a filament change (`NotInTheMiddle`).

| Rule | What happens without it |
| --- | --- |
| `EachPress`: each press on a heat key starts the time again | The heat goes off a minute after somebody has switched it on |
| `SeesHeat`: heat that was not switched on in the app gets a time as well | It stays on, also after each restart of the console |
| `SaysItAgain`: the console says it once more if the heat is still on after a minute | The message got lost, and it stays on |
| `WaitsForChange`: not in the middle of a filament change | The filament is pulled through a cold nozzle |
| `NotIfStuck`: but a change that is stuck does not keep it waiting | One jammed filament, and the nozzle stays hot all night |

## `Lists.tla`: the phone shows what is there

The live connection only tells that a list has changed: the files, the timelapses, the log, what the guard has stopped, and the settings. The app then asks for it. Answers can come late or not at all, and the app can be open in two windows. The claims: in the end each window shows the list as it is (`InTheEnd`), and never goes back to an older one (`NeverBack`).

| Rule | What happens without it |
| --- | --- |
| `ListFirst`: the console has the new list before it tells that there is one | The app asks at once and gets the old one |
| `EachConnection`: the app asks after every connection, whatever the number says | The console has started again and counts from zero, and by chance the number is the one the app knows |
| `OnlyLatest`: an answer to an older question is thrown away | It comes last, and the list goes back in time |
| `AsksAgain`: a question without an answer is asked once more | The old list stays until something else changes |
| `OwnMemory`: a window compares a new list with the one it shows, and not with the one that is kept on the phone | The other window has kept it already, so this one takes it for nothing new |

## `Walls.lean`: every packet there is

A line-by-line copy of the rules in [`crates/guard/files/rules.nft`](../crates/guard/files/rules.nft), and what they do with any packet, whatever addresses, ports and protocol it has.

- From the printer, the first wall lets in three things: answers in conversations that the server began, errors about those, and the question for an address (`first_wall`).
- The second wall lets in no more than that, whatever the first one does, also if it is empty (`second_wall`). Nothing from the printer ever leaves the server again (`nothing_goes_on`).
- A packet that finds a hole in the first wall is stopped, and it is an alarm (`a_hole_is_found`). As long as the first wall is whole there is no false alarm (`no_false_alarm`), and the server's own packets never cause one (`no_alarm_of_its_own`).
- Nobody reaches the printer through the server (`nobody_gets_through`). On the server only the console begins to talk to it, on the ports that it needs (`only_the_console_begins`).
- The console itself goes nowhere else (`the_console_stays`), and it cannot ask a name server (`the_console_asks_no_name_server`). While the Wi-Fi is off, nothing that is meant for the printer goes to the router at home (`nothing_goes_astray`), and looking for the printer then does not count as a try to get out (`looking_for_the_printer_is_no_escape`).
- The app calls each try what the rules have counted it as: nearby, time, home or internet (`every_try_has_its_kind`).

Whoever changes the rules has to change this file as well. The copy is checked by reading, and by nothing else.

## `Counts.lean`: numbers across a restart

The kernel counts from zero again whenever the rules are loaded, and the console adds up the differences. The sum is never too high, and what is missing from it was counted after the last look before a loading (`nothing_twice`). With a look right before every loading it is exact (`exact`). For that, each look has to say from which loading its number is: a number that is lower than before is not enough of a sign (`the_number_is_not_enough`).

## What this does not show

- It shows that the plan is right, not that the program follows it. That is what the tests of the program are for, and each part of the program that carries out a rule has a test for it.
- What was counted between the last look and a power cut is lost, and so is what is caught in the few hundredths of a second between a deployment's look and its new rules. Such a packet is stopped all the same, but nobody hears of it.
- The console forgets a start that was called off when it starts again itself, and two minutes after the app has given that start up.
- The printer refuses a start while it prints, and whoever starts a print at its own screen has looked at the bed. Both are assumptions.
- If somebody starts a print at the printer in the very second in which the time for the heat is over, the printer hears both.
- The printer, the radio and the phone are not part of any model.
