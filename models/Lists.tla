------------------------------- MODULE Lists --------------------------------
(* The lists that the app shows: files, timelapses, the log, what the guard    *)
(* stopped, and the settings. The live connection only tells that one of them  *)
(* has changed, by a number that counts up. The app then asks for the list,    *)
(* and keeps it for the next time it is opened. Answers can come in any order  *)
(* or not at all, the connection can end, the service can start again, and the *)
(* app can be open in two windows that share what is kept.                     *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  Changes,         \* the list changes this often
  Breaks,          \* a connection ends, or the service starts again, at most this often
  ListFirst,       \* the service has the new list before it tells that there is one
  EachConnection,  \* the app asks after every connection, whatever the number says
  OnlyLatest,      \* an answer to an older question is thrown away
  AsksAgain,       \* a question without an answer is asked once more
  OwnMemory        \* a window compares a list with the one it shows, and not with the one that is kept

VARIABLES
  list,    \* the list as the service has it: how often it has changed
  number,  \* what the service tells about it
  doing,   \* the service is in the middle of a change
  left,    \* so many connections may still end
  linked,  \* for each window: it has a connection
  heard,   \* the number that it has heard last
  latest,  \* its latest question: "none", "asked", or the answer that is on its way
  older,   \* the answers to earlier questions that are still on their way
  shown,   \* the list that it shows
  kept     \* the list that is kept on the phone

vars == <<list, number, doing, left, linked, heard, latest, older, shown, kept>>

Windows == {"app", "browser"}
Nothing == [is |-> "none", list |-> 0]
Asked == [is |-> "asked", list |-> 0]
Answer(which) == [is |-> "answer", list |-> which]

Init ==
  /\ list = 0 /\ number = 0 /\ doing = FALSE /\ left = Breaks
  /\ linked = [window \in Windows |-> FALSE] /\ heard = [window \in Windows |-> 0]
  /\ latest = [window \in Windows |-> Nothing] /\ older = [window \in Windows |-> {}]
  /\ shown = [window \in Windows |-> 0] /\ kept = 0

----------------------------------------------------------------------------
\* A change has two parts: the list, and telling that it has changed.
BeginChange ==
  /\ ~doing /\ list < Changes /\ doing' = TRUE
  /\ IF ListFirst THEN list' = list + 1 /\ UNCHANGED number ELSE number' = number + 1 /\ UNCHANGED list
  /\ UNCHANGED <<left, linked, heard, latest, older, shown, kept>>

EndChange ==
  /\ doing /\ doing' = FALSE
  /\ IF ListFirst THEN number' = number + 1 /\ UNCHANGED list ELSE list' = list + 1 /\ UNCHANGED number
  /\ UNCHANGED <<left, linked, heard, latest, older, shown, kept>>

\* The lists are on the disk. The number begins at zero again.
Restart ==
  /\ ~doing /\ left > 0 /\ left' = left - 1 /\ number' = 0
  /\ linked' = [window \in Windows |-> FALSE]
  /\ UNCHANGED <<list, doing, heard, latest, older, shown, kept>>

----------------------------------------------------------------------------
\* If the question before this one has no answer yet, it gets one now, or never.
Ask(window) ==
  /\ latest' = [latest EXCEPT ![window] = Asked]
  /\ older' = [older EXCEPT ![window] = @ \cup
       IF latest[window] = Asked THEN {Answer(list)} ELSE {latest[window]} \ {Nothing}]

\* The first message holds the whole state.
Connect(window) ==
  /\ ~linked[window] /\ linked' = [linked EXCEPT ![window] = TRUE]
  /\ heard' = [heard EXCEPT ![window] = number]
  /\ IF EachConnection \/ heard[window] # number THEN Ask(window) ELSE UNCHANGED <<latest, older>>
  /\ UNCHANGED <<list, number, doing, left, shown, kept>>

Break(window) ==
  /\ linked[window] /\ left > 0 /\ left' = left - 1 /\ linked' = [linked EXCEPT ![window] = FALSE]
  /\ UNCHANGED <<list, number, doing, heard, latest, older, shown, kept>>

Hear(window) ==
  /\ linked[window] /\ heard[window] # number /\ heard' = [heard EXCEPT ![window] = number] /\ Ask(window)
  /\ UNCHANGED <<list, number, doing, left, linked, shown, kept>>

\* The service answers with the list that it has at that moment.
Reply(window) ==
  /\ latest[window] = Asked /\ latest' = [latest EXCEPT ![window] = Answer(list)]
  /\ UNCHANGED <<list, number, doing, left, linked, heard, older, shown, kept>>

Show(window, which) ==
  /\ shown' = [shown EXCEPT ![window] = IF OwnMemory \/ kept # which THEN which ELSE @]
  /\ kept' = which

Arrive(window) ==
  /\ latest[window].is = "answer" /\ latest' = [latest EXCEPT ![window] = Nothing]
  /\ Show(window, latest[window].list)
  /\ UNCHANGED <<list, number, doing, left, linked, heard, older>>

ArriveLate(window) ==
  /\ \E answer \in older[window]:
       /\ older' = [older EXCEPT ![window] = @ \ {answer}]
       /\ IF OnlyLatest THEN UNCHANGED <<shown, kept>> ELSE Show(window, answer.list)
  /\ UNCHANGED <<list, number, doing, left, linked, heard, latest>>

\* Without a connection there is no use in asking again. The next connection does it.
GetLost(window) ==
  /\ latest[window] # Nothing
  /\ latest' = [latest EXCEPT ![window] = IF AsksAgain /\ linked[window] THEN Asked ELSE Nothing]
  /\ UNCHANGED <<list, number, doing, left, linked, heard, older, shown, kept>>

Next ==
  \/ BeginChange \/ EndChange \/ Restart
  \/ \E window \in Windows: \/ Connect(window) \/ Break(window) \/ Hear(window) \/ Reply(window)
                            \/ Arrive(window) \/ ArriveLate(window) \/ GetLost(window)

\* Both windows are looked at, so they connect again. Not every answer gets lost.
Spec ==
  /\ Init /\ [][Next]_vars /\ WF_vars(EndChange)
  /\ \A window \in Windows: /\ WF_vars(Connect(window)) /\ WF_vars(Hear(window))
                            /\ WF_vars(Reply(window)) /\ SF_vars(Arrive(window))

----------------------------------------------------------------------------
\* In the end each window shows the list as it is. An older one never takes the place of a newer one.
InTheEnd == <>[](\A window \in Windows: shown[window] = list)
NeverBack == [][\A window \in Windows: shown'[window] >= shown[window]]_vars

\* Must break: it says that the interesting case never comes up.
NeverSeen ==
  ~(\E window \in Windows: Answer(0) \in older[window] /\ latest[window] = Answer(2) /\ shown[window] = 1)
=============================================================================
