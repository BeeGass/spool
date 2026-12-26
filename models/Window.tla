------------------------------- MODULE Window -------------------------------
(* The fifteen minutes in which any device with the password may join, which   *)
(* is how another printer comes into the Wi-Fi. The helper opens the list of   *)
(* devices, and a second press leaves only the one that is there. If nobody    *)
(* presses, the watcher closes the list once the time is over. hostapd reads   *)
(* the list when it starts and when it is told to, and keeps it in memory. Any *)
(* program can be killed at any step, hostapd can start again by itself, and   *)
(* the machine can lose its power.                                             *)
EXTENDS Naturals

CONSTANTS
  MarkFirst,   \* before a printer is pinned, the time is marked as over
  ForgetLast,  \* the mark goes away only after hostapd has heard of the new list
  GoesOn,      \* the watcher finishes what somebody else has begun: the mark alone is enough for it
  NoMarkEnds,  \* a list that is open without a mark gets closed as well
  TellAnyway,  \* hostapd is told in any case, not only if it was running when the look began
  OneAtATime,  \* the helper and the watcher exclude each other
  NotNobody    \* before the first printer has been pinned, the watcher leaves the list alone

VARIABLES
  list,    \* on the disk: the device that is pinned, and whether any other one may join as well
  mark,    \* in memory: "none", the time "runs", or it is "over"
  wifi,    \* hostapd: "off", it "starts", it has read the list but "waits" with its answers, or "on"
  held,    \* the list as hostapd knows it
  helper,  \* what the helper is about to do
  asked,   \* what it was asked for: "open", or the device that is to be pinned
  watcher, \* what the watcher is about to do
  read,    \* the list as each of the two has read it
  ran,     \* whether hostapd was running when the watcher's look began
  turn,    \* who has the lock
  told     \* the last answer that somebody has got: "nothing", "open", or the pinned device

vars == <<list, mark, wifi, held, helper, asked, watcher, read, ran, turn, told>>

Devices == {"old", "new"}
Nothing == [who |-> "nobody", open |-> FALSE]
Knows == wifi \in {"waits", "on"}

\* A new system: nobody is pinned, so any device may join.
Init ==
  /\ list = [who |-> "nobody", open |-> TRUE] /\ mark = "none" /\ wifi = "off" /\ held = Nothing
  /\ helper = "gone" /\ asked = "open" /\ watcher = "gone"
  /\ read = [helper |-> Nothing, watcher |-> Nothing] /\ ran = FALSE /\ turn = "free"
  /\ told = "nothing"

Take(who) == (OneAtATime => turn = "free") /\ turn' = IF OneAtATime THEN who ELSE turn
GiveBack(who) == turn' = IF turn = who THEN "free" ELSE turn

\* hostapd reads the list again. If it does not answer, or refuses, systemd starts it again, unless it is
\* off.
Tell ==
  \/ wifi = "on" /\ held' = list /\ UNCHANGED wifi
  \/ wifi # "off" /\ wifi' = "starts" /\ held' = Nothing
  \/ wifi = "off" /\ UNCHANGED <<wifi, held>>

----------------------------------------------------------------------------
\* Somebody presses. Both need a Wi-Fi that answers. A device can be pinned if hostapd lets it in.
AskOpen ==
  /\ helper = "gone" /\ wifi = "on" /\ list.who # "nobody" /\ Take("helper")
  /\ helper' = "marks" /\ asked' = "open" /\ read' = [read EXCEPT !.helper = list]
  /\ told' = "nothing" /\ UNCHANGED <<list, mark, wifi, held, watcher, ran>>

AskPin(device) ==
  /\ helper = "gone" /\ wifi = "on" /\ (held.open \/ held.who = device) /\ Take("helper")
  /\ helper' = (IF MarkFirst THEN "marks" ELSE "writes") /\ asked' = device
  /\ told' = "nothing" /\ UNCHANGED <<list, mark, wifi, held, watcher, read, ran>>

HelperMarks ==
  /\ helper = "marks" /\ helper' = "writes" /\ mark' = (IF asked = "open" THEN "runs" ELSE "over")
  /\ UNCHANGED <<list, wifi, held, asked, watcher, read, ran, turn, told>>

HelperWrites ==
  /\ helper = "writes"
  /\ list' = (IF asked = "open" THEN [read.helper EXCEPT !.open = TRUE] ELSE [who |-> asked, open |-> FALSE])
  /\ helper' = (IF asked # "open" /\ ~ForgetLast THEN "forgets" ELSE "tells")
  /\ UNCHANGED <<mark, wifi, held, asked, watcher, read, ran, turn, told>>

HelperTells ==
  /\ helper = "tells" /\ Tell
  /\ helper' = (IF asked # "open" /\ ForgetLast THEN "forgets" ELSE "answers")
  /\ UNCHANGED <<list, mark, asked, watcher, read, ran, turn, told>>

HelperForgets ==
  /\ helper = "forgets" /\ mark' = "none" /\ helper' = (IF ForgetLast THEN "answers" ELSE "tells")
  /\ UNCHANGED <<list, wifi, held, asked, watcher, read, ran, turn, told>>

HelperAnswers ==
  /\ helper = "answers" /\ helper' = "gone" /\ told' = asked /\ GiveBack("helper")
  /\ UNCHANGED <<list, mark, wifi, held, asked, watcher, read, ran>>

----------------------------------------------------------------------------
\* The watcher. After a restart of the machine the mark is gone, and nobody knows any more when the time
\* began.
StartWatcher ==
  /\ watcher = "gone" /\ watcher' = "rests"
  /\ UNCHANGED <<list, mark, wifi, held, helper, asked, read, ran, turn, told>>

Closes ==
  /\ NotNobody => list.who # "nobody"
  /\ CASE mark = "runs" -> FALSE [] mark = "over" -> GoesOn \/ list.open [] OTHER -> NoMarkEnds /\ list.open

Look ==
  /\ watcher = "rests" /\ Closes /\ Take("watcher") /\ watcher' = "writes"
  /\ read' = [read EXCEPT !.watcher = list] /\ ran' = (wifi = "on")
  /\ UNCHANGED <<list, mark, wifi, held, helper, asked, told>>

WatcherWrites ==
  /\ watcher = "writes" /\ watcher' = (IF ForgetLast THEN "tells" ELSE "forgets")
  /\ list' = [read.watcher EXCEPT !.open = FALSE]
  /\ UNCHANGED <<mark, wifi, held, helper, asked, read, ran, turn, told>>

WatcherTells ==
  /\ watcher = "tells" /\ (IF TellAnyway \/ ran THEN Tell ELSE UNCHANGED <<wifi, held>>)
  /\ IF ForgetLast THEN watcher' = "forgets" /\ UNCHANGED turn ELSE watcher' = "rests" /\ GiveBack("watcher")
  /\ UNCHANGED <<list, mark, helper, asked, read, ran, told>>

WatcherForgets ==
  /\ watcher = "forgets" /\ mark' = "none"
  /\ IF ForgetLast THEN watcher' = "rests" /\ GiveBack("watcher") ELSE watcher' = "tells" /\ UNCHANGED turn
  /\ UNCHANGED <<list, wifi, held, helper, asked, read, ran, told>>

----------------------------------------------------------------------------
TimeIsOver ==
  /\ mark = "runs" /\ mark' = "over"
  /\ UNCHANGED <<list, wifi, held, helper, asked, watcher, read, ran, turn, told>>

WifiStarts ==
  /\ wifi = "off" /\ watcher # "gone" /\ wifi' = "starts"
  /\ UNCHANGED <<list, mark, held, helper, asked, watcher, read, ran, turn, told>>

WifiReads ==
  /\ wifi = "starts" /\ wifi' = "waits" /\ held' = list
  /\ UNCHANGED <<list, mark, helper, asked, watcher, read, ran, turn, told>>

WifiAnswers ==
  /\ wifi = "waits" /\ wifi' = "on"
  /\ UNCHANGED <<list, mark, held, helper, asked, watcher, read, ran, turn, told>>

WifiEnds ==
  /\ wifi # "off" /\ wifi' = "off" /\ held' = Nothing
  /\ UNCHANGED <<list, mark, helper, asked, watcher, read, ran, turn, told>>

KillHelper ==
  /\ helper # "gone" /\ helper' = "gone" /\ GiveBack("helper")
  /\ UNCHANGED <<list, mark, wifi, held, asked, watcher, read, ran, told>>

\* hostapd ends with the watcher, as in the model Guard.
KillWatcher ==
  /\ watcher # "gone" /\ watcher' = "gone" /\ GiveBack("watcher") /\ wifi' = "off" /\ held' = Nothing
  /\ UNCHANGED <<list, mark, helper, asked, read, ran, told>>

PowerCut ==
  /\ mark' = "none" /\ wifi' = "off" /\ held' = Nothing /\ helper' = "gone" /\ watcher' = "gone"
  /\ turn' = "free" /\ told' = (IF told = "open" THEN "nothing" ELSE told)
  /\ UNCHANGED <<list, asked, read, ran>>

HelperStep == HelperMarks \/ HelperWrites \/ HelperTells \/ HelperForgets \/ HelperAnswers
WatcherStep == WatcherWrites \/ WatcherTells \/ WatcherForgets
Next ==
  \/ AskOpen \/ (\E device \in Devices: AskPin(device)) \/ HelperStep \/ KillHelper
  \/ StartWatcher \/ Look \/ WatcherStep \/ KillWatcher
  \/ TimeIsOver \/ WifiStarts \/ WifiReads \/ WifiAnswers \/ WifiEnds \/ PowerCut

\* Time passes, nobody hangs forever, and not every single try gets killed.
Fairness ==
  /\ WF_vars(TimeIsOver) /\ WF_vars(HelperStep) /\ SF_vars(HelperWrites) /\ SF_vars(HelperTells)
  /\ WF_vars(StartWatcher) /\ SF_vars(Look)
  /\ SF_vars(WatcherWrites) /\ SF_vars(WatcherTells) /\ SF_vars(WatcherForgets)
Spec == Init /\ [][Next]_vars /\ Fairness

----------------------------------------------------------------------------
\* Any device may join only while the time runs, and hostapd goes by the list on the disk. This cannot be
\* true at every moment, but it always becomes true again.
AsItShouldBe ==
  /\ list.open => list.who = "nobody" \/ mark = "runs"
  /\ Knows => held = list
Closed == []<>AsItShouldBe

\* An answer holds from the moment somebody gets it until the next press.
PinnedIsPinned == told \in Devices => list = [who |-> told, open |-> FALSE] /\ (Knows => held = list)
OpenIsOpen == told = "open" /\ mark = "runs" => list.open /\ (Knows => held = list)
SomebodyMay == list.open \/ list.who # "nobody"

\* Must break: it says that the interesting case never comes up.
NeverSeen == ~(watcher = "tells" /\ wifi = "waits" /\ held.open /\ ~list.open)
=============================================================================
