------------------------------- MODULE Start --------------------------------
(* The way from the tick "The bed is clear" to a print. The service can start  *)
(* one, and so can somebody at the printer's own screen. What was printed      *)
(* stays on the bed until somebody takes it off. The connection can break at   *)
(* any moment and come back, and so can the service. The printer says when     *)
(* something begins or ends. That arrives in order, and while the connection   *)
(* works it takes less than one step of time, which is fifteen seconds.        *)
EXTENDS Naturals, Sequences

CONSTANTS
  Silent,           \* after so many steps without a word, the printer does not answer
  Soonest,          \* a print that is stopped before leaves nothing on the bed
  Patience,         \* after so many steps the app says that a start did not work
  GoneWithPrint,    \* the tick goes when the printer is seen to begin, whoever told it to
  GoneWithSilence,  \* it goes when the printer does not answer
  GoneWithRestart,  \* it goes when the service stops
  NotDuringPrint,   \* nobody can set it during a print
  LookAgain,        \* it is looked at once more when the file is copied, before the printer is told
  SoonOrNever,      \* a message that does not arrive within one step ends the connection
  CutOff,           \* a connection that ends takes along what it has not delivered
  KnowLate          \* a start that did not work in time is still known when it does work

VARIABLES
  bed,      \* "clear", or there is a "part" on it
  printer,  \* what it does: "nothing", or it was "told" and has not begun, or it prints what the "app"
            \* or somebody at its "screen" has started
  age,      \* how long it has been printing
  air,      \* the radio carries something
  open,     \* there is a connection
  sent,     \* what is under way to the printer: "start" and "stop"
  old,      \* a "start" is still under way in a connection that has ended
  news,     \* what is under way to the service: what the printer does
  up,       \* the service runs
  quiet,    \* how long it has heard nothing
  tick,
  start,    \* what it does about a start: "nothing", "copying" the file, or it has "told" the printer
  seen,     \* what the printer does, as far as it knows
  waits,    \* how long it has been waiting for the printer to begin
  stop,     \* Stop was pressed since
  late,     \* a start that did not work in time: "none", "wanted", or "stopped"
  called,   \* Stop was pressed for a start, and Start has not been pressed again
  harm,     \* a print has begun on top of a part
  lied,     \* the app had said that a start did not work, and then the printer heard of it
  ignored   \* a print was called off before it began, and goes on as if nothing had happened

world == <<bed, printer, age, air>>
way == <<open, sent, old, news>>
service == <<up, quiet, tick, start, seen, waits, stop, late>>
history == <<called, harm, lied, ignored>>
vars == <<world, way, service, history>>

Init ==
  /\ bed \in {"clear", "part"} /\ printer = "nothing" /\ age = 0 /\ air = TRUE
  /\ open = FALSE /\ sent = <<>> /\ old = FALSE /\ news = <<>>
  /\ up = TRUE /\ quiet = Silent /\ tick = FALSE /\ start = "nothing" /\ seen = "nothing"
  /\ waits = 0 /\ stop = FALSE /\ late = "none"
  /\ called = FALSE /\ harm = FALSE /\ lied = FALSE /\ ignored = FALSE

Prints(what) == what \in {"app", "screen"}
Tell(what) == sent' = IF open THEN Append(sent, what) ELSE sent
HangUp ==
  /\ open' = FALSE /\ sent' = <<>> /\ news' = <<>>
  /\ old' = (old \/ (~CutOff /\ \E n \in 1..Len(sent): sent[n] = "start"))

----------------------------------------------------------------------------
\* What somebody does with the app. Whoever sets the tick has looked, so it is true at that moment.
SetTick ==
  /\ up /\ ~tick /\ bed = "clear" /\ quiet < Silent /\ start = "nothing"
  /\ (NotDuringPrint => ~Prints(seen)) /\ tick' = TRUE
  /\ UNCHANGED <<world, way, up, quiet, start, seen, waits, stop, late, history>>

PressStart ==
  /\ up /\ tick /\ start = "nothing" /\ ~Prints(seen) /\ quiet < Silent /\ start' = "copying"
  /\ UNCHANGED <<world, way, up, quiet, tick, seen, waits, stop, late, history>>

PressStop ==
  /\ up
  /\ \/ /\ start = "copying" /\ start' = "nothing"
        /\ UNCHANGED <<sent, stop, called>>
     \/ /\ start = "told" /\ ~stop /\ stop' = TRUE /\ called' = TRUE /\ Tell("stop")
        /\ UNCHANGED start
     \/ /\ start = "nothing" /\ Prints(seen) /\ sent = <<>> /\ Tell("stop")
        /\ UNCHANGED <<start, stop, called>>
  /\ UNCHANGED <<world, open, old, news, up, quiet, tick, seen, waits, late, harm, lied, ignored>>

----------------------------------------------------------------------------
\* The file is on the stick, and the printer is told.
Copied ==
  /\ up /\ start = "copying"
  /\ IF LookAgain /\ ~tick
     THEN start' = "nothing" /\ UNCHANGED <<sent, stop, called>>
     ELSE start' = "told" /\ stop' = FALSE /\ called' = FALSE /\ Tell("start")
  /\ UNCHANGED <<world, open, old, news, up, quiet, tick, seen, waits, late, harm, lied, ignored>>

\* The service reads what the printer does. If it prints, that is the start it is waiting for, or one
\* that did not work in time, or somebody else has started it.
Hear ==
  /\ up /\ open /\ air /\ news # <<>> /\ news' = Tail(news) /\ quiet' = 0
  /\ LET now == Head(news)
         mine == now = "app" /\ start = "told"
         after == now = "app" /\ ~mine /\ late # "none"
         again == (mine /\ stop) \/ (after /\ late = "stopped") IN
     /\ seen' = now /\ tick' = (tick /\ ~(GoneWithPrint /\ Prints(now)))
     /\ start' = (IF mine \/ (Prints(now) /\ start = "copying") THEN "nothing" ELSE start)
     /\ stop' = (stop /\ ~mine) /\ late' = (IF after THEN "none" ELSE late)
     /\ IF again THEN Tell("stop") ELSE UNCHANGED sent
     /\ called' = (called /\ now # "app")
     /\ ignored' = (ignored \/ (called /\ now = "app" /\ ~again))
  /\ waits' = (IF start' = "told" THEN waits ELSE 0)
  /\ UNCHANGED <<world, open, old, up, harm, lied>>

----------------------------------------------------------------------------
\* The printer. While it prints, or is about to, it refuses to start something else.
Say(what) == news' = IF open THEN Append(news, what) ELSE news
Few == Len(news) < 2

End ==
  /\ printer' = "nothing" /\ age' = 0 /\ bed' = (IF age = Soonest THEN "part" ELSE bed)
  /\ Say("nothing")

Deliver ==
  /\ open /\ air /\ sent # <<>> /\ Few /\ sent' = Tail(sent)
  /\ CASE Head(sent) = "start" /\ printer = "nothing" ->
            printer' = "told" /\ UNCHANGED <<bed, age, news>>
       [] Head(sent) = "stop" /\ Prints(printer) -> End
       [] OTHER -> UNCHANGED <<bed, printer, age, news>>
  /\ UNCHANGED <<air, open, old, service, history>>

DeliverOld ==
  /\ old /\ air /\ old' = FALSE
  /\ printer' = (IF printer = "nothing" THEN "told" ELSE printer)
  /\ lied' = (lied \/ start # "told")
  /\ UNCHANGED <<bed, age, air, open, sent, news, service, called, harm, ignored>>

Begin ==
  /\ printer = "told" /\ Few /\ printer' = "app" /\ age' = 0 /\ Say("app")
  /\ harm' = (harm \/ bed = "part")
  /\ UNCHANGED <<bed, air, open, sent, old, service, called, lied, ignored>>

\* Somebody at the printer sees the bed.
BeginThere ==
  /\ printer = "nothing" /\ bed = "clear" /\ Few /\ printer' = "screen" /\ age' = 0 /\ Say("screen")
  /\ UNCHANGED <<bed, air, open, sent, old, service, history>>

EndThere ==
  /\ Prints(printer) /\ Few /\ End
  /\ UNCHANGED <<air, open, sent, old, service, history>>

TakeOff ==
  /\ bed = "part" /\ bed' = "clear"
  /\ UNCHANGED <<printer, age, air, way, service, history>>

----------------------------------------------------------------------------
Break ==
  /\ air' = ~air
  /\ UNCHANGED <<bed, printer, age, way, service, history>>

Disconnect ==
  /\ open /\ HangUp
  /\ UNCHANGED <<world, service, history>>

\* A connection begins with what the printer does at that moment.
Connect ==
  /\ up /\ ~open /\ air /\ open' = TRUE
  /\ news' = <<IF Prints(printer) THEN printer ELSE "nothing">>
  /\ UNCHANGED <<world, sent, old, service, history>>

StopService ==
  /\ up /\ up' = FALSE /\ HangUp /\ quiet' = Silent /\ tick' = (tick /\ ~GoneWithRestart)
  /\ start' = "nothing" /\ seen' = "nothing" /\ waits' = 0 /\ stop' = FALSE /\ late' = "none"
  /\ called' = FALSE
  /\ UNCHANGED <<world, harm, lied, ignored>>

StartService ==
  /\ ~up /\ up' = TRUE
  /\ UNCHANGED <<world, way, quiet, tick, start, seen, waits, stop, late, history>>

\* One step of time. What was under way has arrived by then, if the connection works.
Pass ==
  LET works == open /\ air
      silent == ~works /\ quiet + 1 >= Silent
      over == start = "told" /\ waits + 1 >= Patience IN
  /\ works => sent = <<>> /\ news = <<>>
  /\ age' = (IF Prints(printer) /\ age < Soonest THEN age + 1 ELSE age)
  /\ quiet' = (IF works THEN 0 ELSE IF silent THEN Silent ELSE quiet + 1)
  /\ tick' = (tick /\ ~(GoneWithSilence /\ up /\ silent))
  /\ IF silent \/ (SoonOrNever /\ sent # <<>>) THEN HangUp ELSE UNCHANGED way
  /\ waits' = (IF start = "told" /\ ~over THEN waits + 1 ELSE 0)
  /\ start' = (IF over THEN "nothing" ELSE start) /\ stop' = (stop /\ ~over)
  /\ late' = (IF over /\ KnowLate THEN (IF stop THEN "stopped" ELSE "wanted") ELSE late)
  /\ UNCHANGED <<bed, printer, air, up, seen, history>>

Next ==
  \/ SetTick \/ PressStart \/ PressStop \/ Copied \/ Hear
  \/ Deliver \/ DeliverOld \/ Begin \/ BeginThere \/ EndThere \/ TakeOff
  \/ Break \/ Disconnect \/ Connect \/ StopService \/ StartService \/ Pass
Spec == Init /\ [][Next]_vars

----------------------------------------------------------------------------
NeverOnPart == ~harm
SaidIsTrue == ~lied
StopCounts == ~ignored

\* Must break: it says that the interesting case never comes up.
NeverSeen == ~(printer = "app" /\ late = "stopped")
=============================================================================
