-------------------------------- MODULE Heat --------------------------------
(* Heat that is on while nothing prints. The app has keys for it, somebody can *)
(* switch it on at the printer's own screen, and the printer heats a nozzle by *)
(* itself in order to change the filament. The service switches all of it off  *)
(* after a while. It knows only what the printer reports, messages can get     *)
(* lost, and the service can start again and has then forgotten everything.    *)
EXTENDS Naturals

CONSTANTS
  Time,           \* how long heat may stay on, in steps
  Restarts,       \* the service starts again at most this often
  EachPress,      \* each press on a heat key starts the time again
  SeesHeat,       \* heat that nobody has switched on in the app gets a time as well
  SaysItAgain,    \* the service says it once more if the heat is still on after a minute
  WaitsForChange, \* it does not switch the heat off in the middle of a filament change
  NotIfStuck      \* but a change that is stuck does not keep it waiting

VARIABLES
  hot,      \* the heat is on
  shown,    \* the service has heard that it is
  age,      \* how long the service has been counting, up to Time, or Never
  told,     \* it has told the printer to switch the heat off
  way,      \* that message is on its way
  change,   \* the filament change: "none", it "moves", or it is "stuck"
  pressed,  \* how long ago the last press on a heat key was, up to Time
  left,     \* so many restarts may still come
  early,    \* the heat was switched off before its time
  cut       \* or in the middle of a change that was moving

vars == <<hot, shown, age, told, way, change, pressed, left, early, cut>>

Never == Time + 1

Init ==
  /\ hot = FALSE /\ shown = FALSE /\ age = Never /\ told = FALSE /\ way = FALSE
  /\ change = "none" /\ pressed = Time /\ left = Restarts /\ early = FALSE /\ cut = FALSE

Older(time) == IF time < Time THEN time + 1 ELSE time

----------------------------------------------------------------------------
\* The messages arrive in the order in which they were sent, so an older one is through before this one.
Press ==
  /\ hot' = TRUE /\ way' = FALSE /\ pressed' = 0 /\ told' = FALSE
  /\ age' = (IF EachPress \/ age = Never THEN 0 ELSE age)
  /\ UNCHANGED <<shown, change, left, early, cut>>

AtThePrinter ==
  /\ hot' = ~hot /\ UNCHANGED <<shown, age, told, way, change, pressed, left, early, cut>>

Report ==
  /\ shown' = hot
  /\ age' = (IF ~hot THEN Never ELSE IF age = Never /\ SeesHeat THEN 0 ELSE age)
  /\ told' = (told /\ hot)
  /\ UNCHANGED <<hot, way, change, pressed, left, early, cut>>

TimePasses ==
  /\ age' = Older(age) /\ pressed' = Older(pressed)
  /\ UNCHANGED <<hot, shown, told, way, change, left, early, cut>>

----------------------------------------------------------------------------
\* The printer heats for a change by itself. If the filament does not get further, it waits.
BeginChange ==
  /\ change = "none" /\ change' = "moves" /\ hot' = TRUE
  /\ UNCHANGED <<shown, age, told, way, pressed, left, early, cut>>

GetStuck ==
  /\ change = "moves" /\ change' = "stuck"
  /\ UNCHANGED <<hot, shown, age, told, way, pressed, left, early, cut>>

\* Somebody has helped, or it is done or given up. The heat may stay on after that.
GoOn ==
  /\ change = "stuck" /\ change' = "moves" /\ hot' = TRUE
  /\ UNCHANGED <<shown, age, told, way, pressed, left, early, cut>>

EndChange ==
  /\ change # "none" /\ change' = "none"
  /\ UNCHANGED <<hot, shown, age, told, way, pressed, left, early, cut>>

----------------------------------------------------------------------------
SwitchOff ==
  /\ shown /\ age = Time /\ ~way /\ (told => SaysItAgain)
  /\ CASE change = "moves" -> ~WaitsForChange [] change = "stuck" -> NotIfStuck [] OTHER -> TRUE
  /\ way' = TRUE /\ told' = TRUE
  /\ early' = (early \/ pressed < Time) /\ cut' = (cut \/ change = "moves")
  /\ UNCHANGED <<hot, shown, age, change, pressed, left>>

Arrive ==
  /\ way /\ way' = FALSE /\ hot' = FALSE
  /\ UNCHANGED <<shown, age, told, change, pressed, left, early, cut>>

GetLost ==
  /\ way /\ way' = FALSE /\ UNCHANGED <<hot, shown, age, told, change, pressed, left, early, cut>>

Restart ==
  /\ left > 0 /\ left' = left - 1 /\ shown' = FALSE /\ age' = Never /\ told' = FALSE /\ way' = FALSE
  /\ UNCHANGED <<hot, change, pressed, early, cut>>

Next ==
  \/ Press \/ AtThePrinter \/ Report \/ TimePasses \/ BeginChange \/ GetStuck \/ GoOn \/ EndChange
  \/ SwitchOff \/ Arrive \/ GetLost \/ Restart

\* Time passes, the printer reports again and again, and not every message gets lost.
Spec ==
  /\ Init /\ [][Next]_vars
  /\ WF_vars(TimePasses) /\ WF_vars(Report) /\ SF_vars(SwitchOff) /\ SF_vars(Arrive)

----------------------------------------------------------------------------
\* Heat never stays on for good, unless somebody keeps pressing or a filament is on its way.
GoesOff == []<>(~hot \/ pressed < Time \/ change = "moves")

NotEarly == ~early
NotInTheMiddle == ~cut

\* Must break: it says that the interesting case never comes up.
NeverSeen == ~(told /\ way /\ change = "stuck" /\ left < Restarts)
=============================================================================
