------------------------------- MODULE Guard --------------------------------
(* The alarm. The kernel stops the printer's packets at two walls and counts   *)
(* what only the second one caught. The watcher reads that number, and if it   *)
(* is not zero, or if the rules are gone, it writes an alarm and switches the  *)
(* Wi-Fi off. Somebody can end the alarm, which loads the rules afresh. A      *)
(* deployment can load other rules at any time, which sets the counters back   *)
(* to zero. Any program can be killed at any step, and the machine can be shut *)
(* down or lose its power.                                                     *)
EXTENDS Naturals

CONSTANTS
  AlarmFirst,      \* the alarm is written before the Wi-Fi goes off
  Flush,           \* it is on the disk before anything else happens
  KeepsOff,        \* the Wi-Fi does not start while there is an alarm
  Bound,           \* it goes off when the watcher ends
  FirstLook,       \* it starts only after the watcher's first look
  StartingCounts,  \* a Wi-Fi that is just starting is switched off like one that runs
  OnlyInAlarm,     \* asked to switch the Wi-Fi on, the helper leaves the rules alone if there is no alarm
  ReadBack,        \* it ends the alarm only if the rules are there afterwards
  FlushEnd,        \* the disk knows that the alarm is over before the Wi-Fi starts
  OneAtATime,      \* reading the rules and acting on it, and ending an alarm, exclude each other
  LookFirst,       \* a deployment looks at the counters before it loads other rules
  LastLook         \* a shutdown looks at them once more after the Wi-Fi has gone off

VARIABLES
  up,      \* the machine: it "runs", it "ends", or it is "off"
  rules,   \* "whole", "holed": the first wall lets something through, or "gone"
  past,    \* the kernel has counted something past the first wall
  wifi,    \* "off", "starting", "on"
  alarm,   \* "none", "written" but not on the disk yet, "kept" there, or "ended" but not on the disk yet
  look,    \* what each of those who look is doing. "gone": it is not there
  bad,     \* and whether what it has read is a reason for an alarm
  ready,   \* the watcher has looked once since it started
  ask,     \* what the helper is doing that switches the Wi-Fi on
  turn,    \* who has the lock
  owed,    \* something happened that somebody has to hear about, and nobody has been told
  cause,   \* the same, whether anybody was told or not
  wentOff, \* the Wi-Fi was switched off because of an alarm, and nobody has switched it on since
  back,    \* it came back by itself all the same
  missed,  \* a look has ended with the Wi-Fi on, although it had found a reason to switch it off
  false,   \* there was an alarm about something that was over and done with
  blind    \* an alarm has ended without rules

now == <<up, rules, past, wifi, alarm>>
doing == <<look, bad, ready, ask, turn>>
history == <<owed, cause, wentOff, back, missed, false, blind>>
vars == <<now, doing, history>>

\* The watcher looks every ten seconds. The same look is taken by a deployment and by a shutdown.
Lookers == {"watcher", "deployment", "shutdown"}
There == alarm \in {"written", "kept"}
Nobody == [who \in Lookers |-> "gone"]

Init ==
  /\ up = "off" /\ rules = "gone" /\ past = FALSE /\ wifi = "off" /\ alarm = "none"
  /\ look = Nobody /\ bad = [who \in Lookers |-> FALSE] /\ ready = FALSE /\ ask = "gone"
  /\ turn = "free"
  /\ owed = FALSE /\ cause = FALSE /\ wentOff = FALSE /\ back = FALSE /\ missed = FALSE
  /\ false = FALSE /\ blind = FALSE

Boot ==
  /\ up = "off" /\ up' = "runs" /\ rules' \in {"whole", "holed", "gone"}
  /\ cause' = (rules' = "gone")
  /\ UNCHANGED <<past, wifi, alarm, doing, owed, wentOff, back, missed, false, blind>>

----------------------------------------------------------------------------
\* What can go wrong: somebody clears the rules, or a packet finds the hole in the first wall. In the
\* moment between a deployment's look and its new rules nobody would hear of it. During an alarm somebody
\* hears of it anyway.
Between == look["deployment"] \in {"alarms", "flushes", "stops", "ends", "loads"}
News == ~There /\ ~Between

Vanish ==
  /\ up = "runs" /\ rules # "gone" /\ rules' = "gone" /\ past' = FALSE /\ cause' = TRUE
  /\ owed' = (owed \/ (wifi = "on" /\ News))
  /\ UNCHANGED <<up, wifi, alarm, doing, wentOff, back, missed, false, blind>>

SlipPast ==
  /\ wifi = "on" /\ rules = "holed" /\ past' = TRUE /\ cause' = TRUE /\ owed' = (owed \/ News)
  /\ UNCHANGED <<up, rules, wifi, alarm, doing, wentOff, back, missed, false, blind>>

----------------------------------------------------------------------------
\* One look, step by step: read, write the alarm, switch the Wi-Fi off.
Take(who) == turn' = IF OneAtATime THEN who ELSE turn
Free == ~OneAtATime \/ turn = "free"

StartWatcher ==
  /\ up = "runs" /\ look["watcher"] = "gone" /\ look' = [look EXCEPT !["watcher"] = "rests"]
  /\ UNCHANGED <<now, bad, ready, ask, turn, history>>

Read(who) ==
  /\ look[who] = "rests" /\ Free /\ Take(who)
  /\ bad' = [bad EXCEPT ![who] = past \/ rules = "gone"]
  /\ look' = [look EXCEPT ![who] = IF AlarmFirst THEN "alarms" ELSE "stops"]
  /\ UNCHANGED <<now, ready, ask, history>>

Raise(who) ==
  /\ look[who] = "alarms"
  /\ IF bad[who] /\ ~There
     THEN alarm' = "written" /\ owed' = FALSE /\ false' = (false \/ ~cause)
     ELSE UNCHANGED <<alarm, owed, false>>
  /\ look' = [look EXCEPT ![who] = "flushes"]
  /\ UNCHANGED <<up, rules, past, wifi, bad, ready, ask, turn, cause, wentOff, back, missed, blind>>

FlushAlarm(who) ==
  /\ look[who] = "flushes"
  /\ alarm' = (IF alarm = "written" /\ Flush THEN "kept" ELSE alarm)
  /\ look' = [look EXCEPT ![who] = IF AlarmFirst THEN "stops" ELSE "ends"]
  /\ UNCHANGED <<up, rules, past, wifi, bad, ready, ask, turn, history>>

SwitchOff(who) ==
  LET off == There \/ bad[who]
      hears == wifi = "on" \/ (StartingCounts /\ wifi = "starting") IN
  /\ look[who] = "stops"
  /\ wifi' = (IF off /\ hears THEN "off" ELSE wifi)
  /\ wentOff' = (wentOff \/ (off /\ hears)) /\ missed' = (missed \/ (off /\ wifi' # "off"))
  /\ look' = [look EXCEPT ![who] = IF AlarmFirst THEN "ends" ELSE "alarms"]
  /\ UNCHANGED <<up, rules, past, alarm, bad, ready, ask, turn, owed, cause, back, false, blind>>

\* The watcher rests until its next look. A deployment goes on and loads its rules.
EndLook(who) ==
  /\ look[who] = "ends" /\ turn' = (IF turn = who THEN "free" ELSE turn)
  /\ look' = [look EXCEPT ![who] =
       CASE who = "watcher" -> "rests" [] who = "deployment" -> "loads" [] OTHER -> "done"]
  /\ ready' = (ready \/ who = "watcher")
  /\ UNCHANGED <<now, bad, ask, history>>

----------------------------------------------------------------------------
\* hostapd starts by itself whenever nothing speaks against it.
WifiStarts ==
  /\ up = "runs" /\ wifi = "off" /\ (KeepsOff => ~There)
  /\ (Bound => look["watcher"] # "gone") /\ (FirstLook => ready)
  /\ wifi' = "starting" /\ back' = (back \/ wentOff)
  /\ UNCHANGED <<up, rules, past, alarm, doing, owed, cause, wentOff, missed, false, blind>>

WifiIsOn ==
  /\ wifi = "starting" /\ wifi' = "on"
  /\ UNCHANGED <<up, rules, past, alarm, doing, history>>

----------------------------------------------------------------------------
\* Somebody has pressed "Switch the Wi-Fi on again", or the service asks for it without any reason. The
\* rules in the file can be wrong.
AskOn ==
  /\ up = "runs" /\ ask = "gone" /\ Free /\ Take("helper")
  /\ ask' = (IF OnlyInAlarm /\ ~There THEN "starts" ELSE "loads")
  /\ UNCHANGED <<now, look, bad, ready, history>>

LoadAgain ==
  /\ ask = "loads" /\ rules' \in {"whole", "holed", "gone"} /\ past' = FALSE /\ ask' = "checks"
  /\ cause' = (cause \/ rules' = "gone")
  /\ UNCHANGED <<up, wifi, alarm, look, bad, ready, turn, owed, wentOff, back, missed, false, blind>>

Check ==
  /\ ask = "checks"
  /\ IF ReadBack /\ rules = "gone"
     THEN ask' = "gone" /\ turn' = (IF turn = "helper" THEN "free" ELSE turn) /\ UNCHANGED blind
     ELSE ask' = "ends" /\ blind' = (blind \/ rules = "gone") /\ UNCHANGED turn
  /\ UNCHANGED <<now, look, bad, ready, owed, cause, wentOff, back, missed, false>>

EndAlarm ==
  /\ ask = "ends" /\ ask' = "starts"
  /\ alarm' = (CASE alarm \in {"none", "ended"} -> alarm [] FlushEnd -> "none" [] OTHER -> "ended")
  /\ wentOff' = FALSE /\ cause' = (past \/ rules = "gone")
  /\ UNCHANGED <<up, rules, past, wifi, look, bad, ready, turn, owed, back, missed, false, blind>>

SwitchOn ==
  /\ ask = "starts" /\ ask' = "gone" /\ turn' = (IF turn = "helper" THEN "free" ELSE turn)
  /\ UNCHANGED <<now, look, bad, ready, history>>

----------------------------------------------------------------------------
Deploy ==
  /\ up = "runs" /\ look["deployment"] = "gone"
  /\ look' = [look EXCEPT !["deployment"] = IF LookFirst THEN "rests" ELSE "loads"]
  /\ UNCHANGED <<now, bad, ready, ask, turn, history>>

LoadOthers ==
  /\ look["deployment"] = "loads" /\ look' = [look EXCEPT !["deployment"] = "gone"]
  /\ rules' \in {"whole", "holed"} /\ past' = FALSE
  /\ UNCHANGED <<up, wifi, alarm, bad, ready, ask, turn, history>>

\* systemd stops everything that can change the rules, and the Wi-Fi. The watcher ends after that.
ShutDown ==
  /\ up = "runs" /\ look["deployment"] = "gone" /\ ask = "gone" /\ look["watcher"] \in {"rests", "gone"}
  /\ up' = "ends" /\ wifi' = "off"
  /\ look' = [look EXCEPT !["watcher"] = "gone", !["shutdown"] = IF LastLook THEN "rests" ELSE "done"]
  /\ ready' = FALSE
  /\ UNCHANGED <<rules, past, alarm, bad, ask, turn, history>>

Dark ==
  /\ up' = "off" /\ rules' = "gone" /\ past' = FALSE /\ wifi' = "off" /\ look' = Nobody
  /\ bad' = [who \in Lookers |-> FALSE] /\ ready' = FALSE /\ ask' = "gone" /\ turn' = "free"

IsDown ==
  /\ up = "ends" /\ look["shutdown"] = "done" /\ Dark
  /\ alarm' = (CASE alarm = "written" -> "kept" [] alarm = "ended" -> "none" [] OTHER -> alarm)
  /\ UNCHANGED history

\* What is not on the disk yet may be lost. Nobody can know any more what the kernel had counted since
\* the last look. An alarm that somebody has ended and that is back afterwards is about something that was
\* over and done with.
PowerCut ==
  /\ up # "off" /\ Dark
  /\ alarm' \in (IF alarm \in {"written", "ended"} THEN {"none", "kept"} ELSE {alarm})
  /\ false' = (false \/ (alarm = "ended" /\ ask = "gone" /\ alarm' = "kept"))
  /\ owed' = FALSE /\ UNCHANGED <<cause, wentOff, back, missed, blind>>

Kill(who) ==
  /\ look[who] \notin {"gone", "done"}
  /\ look' = [look EXCEPT ![who] = IF who = "shutdown" THEN "rests" ELSE "gone"]
  /\ turn' = (IF turn = who THEN "free" ELSE turn)
  /\ wifi' = (IF who = "watcher" /\ Bound THEN "off" ELSE wifi) /\ ready' = (ready /\ who # "watcher")
  /\ UNCHANGED <<up, rules, past, alarm, bad, ask, history>>

KillHelper ==
  /\ ask # "gone" /\ ask' = "gone" /\ turn' = (IF turn = "helper" THEN "free" ELSE turn)
  /\ UNCHANGED <<now, look, bad, ready, history>>

Next ==
  \/ Boot \/ Vanish \/ SlipPast \/ StartWatcher \/ WifiStarts \/ WifiIsOn
  \/ \E who \in Lookers: \/ Read(who) \/ Raise(who) \/ FlushAlarm(who) \/ SwitchOff(who)
                         \/ EndLook(who) \/ Kill(who)
  \/ AskOn \/ LoadAgain \/ Check \/ EndAlarm \/ SwitchOn \/ KillHelper
  \/ Deploy \/ LoadOthers \/ ShutDown \/ IsDown \/ PowerCut
Spec == Init /\ [][Next]_vars

----------------------------------------------------------------------------
\* As long as nobody has been told, whoever looks next can still find it.
NothingForgotten ==
  owed => past \/ rules = "gone" \/ There \/ \E who \in Lookers: look[who] = "alarms" /\ bad[who]

StaysOff == ~back
OffAtOnce == ~missed
SomebodyLooks == wifi # "off" => look["watcher"] # "gone" /\ ready
NoFalseAlarm == ~false
NeverWithoutRules == ~blind

\* Must break: it says that the interesting case never comes up.
NeverSeen == ~(wentOff /\ look["deployment"] = "loads" /\ ask = "ends")
=============================================================================
