/-!
# The two walls

What the rules in `crates/guard/files/rules.nft` do with every possible packet. Each function here
is one chain, line by line, and the comments are the rules themselves. The second wall is there for the case
that the first one is broken, so everything about it is proven for any first wall whatever.

A packet that is no IP packet does not get here. The kernel answers those that ask for an address, and hands
none of them on.
-/

namespace Walls

/-- An address, as the number that is in the packet. -/
inductive Address where
  | v4 (number : Nat)
  | v6 (number : Nat)
deriving DecidableEq

/-- `printer0`, `lo`, or any other way in or out: the cable, a VPN, a container. -/
inductive Way where
  | radio
  | loopback
  | other
deriving DecidableEq

inductive Protocol where
  | tcp
  | udp
  | icmp
  | igmp
  | other
deriving DecidableEq

/-- What the kernel knows about the conversation that a packet belongs to. -/
inductive State where
  | new
  | established
  | related
  | invalid
deriving DecidableEq

structure Packet where
  comes : Way
  leaves : Way
  src : Address
  dst : Address
  protocol : Protocol
  sport : Nat
  dport : Nat
  syn : Bool
  ack : Bool
  state : State
  /-- It goes against the direction in which the conversation began. -/
  reply : Bool
  /-- Who began the conversation. -/
  beganBy : Address
  /-- The user of the program that sends it, if one on the server does. -/
  user : Option Nat

/-- The three addresses of the printer's network, and the number of the console's user. Nothing here depends
on which ones they are. -/
structure Network where
  host : Nat
  printer : Nat
  everybody : Nat
  console : Nat

inductive Counter where
  | leftovers
  | nearby
  | time
  | home
  | internet
  | gotPast
  | strangers
  | serviceOut
deriving DecidableEq

inductive Verdict where
  | accept
  | drop (counted : Option Counter)
  /-- The sender hears at once that there is no way there. -/
  | reject
deriving DecidableEq

/-! ## The addresses -/

/-- `0.0.0.0` -/
def noAddress : Address := .v4 0

/-- `255.255.255.255` -/
def everyone : Address := .v4 4294967295

/-- `a.b.0.0/bits` holds the numbers from here on, so many. -/
def within (a b size : Nat) (number : Nat) : Prop :=
  a * 16777216 + b * 65536 ≤ number ∧ number < a * 16777216 + b * 65536 + size

/-- `0.0.0.0/8, 169.254.0.0/16, everybody, 224.0.0.0/4, 255.255.255.255`, and `fe80::/10, ff00::/8` -/
def nearby (n : Network) : Address → Prop
  | .v4 a => within 0 0 16777216 a ∨ within 169 254 65536 a ∨ a = n.everybody
      ∨ within 224 0 268435456 a ∨ a = 4294967295
  | .v6 a => 0xfe80 * 2 ^ 112 ≤ a ∧ a < 0xfec0 * 2 ^ 112 ∨ 0xff00 * 2 ^ 112 ≤ a ∧ a < 0x10000 * 2 ^ 112

/-- `10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16`, and `fc00::/7` -/
def home : Address → Prop
  | .v4 a => within 10 0 16777216 a ∨ within 100 64 4194304 a ∨ within 127 0 16777216 a
      ∨ within 172 16 1048576 a ∨ within 192 168 65536 a
  | .v6 a => 0xfc00 * 2 ^ 112 ≤ a ∧ a < 0xfe00 * 2 ^ 112

/-- `322, 990, 8883, 50000-50100` -/
def service (port : Nat) : Prop :=
  port = 322 ∨ port = 990 ∨ port = 8883 ∨ 50000 ≤ port ∧ port ≤ 50100

instance : Decidable (within a b size number) := by unfold within; infer_instance
instance : Decidable (nearby n a) := by cases a <;> unfold nearby <;> infer_instance
instance : Decidable (home a) := by cases a <;> unfold home <;> infer_instance
instance : Decidable (service port) := by unfold service; infer_instance

/-! ## What the printer may send -/

/-- The printer answers in a conversation that the server began. -/
def Answers (n : Network) (p : Packet) : Prop :=
  p.src = .v4 n.printer ∧ p.dst = .v4 n.host ∧ p.state = .established ∧ p.reply = true

/-- An error about such a conversation. -/
def ReportsError (n : Network) (p : Packet) : Prop :=
  p.src = .v4 n.printer ∧ p.dst = .v4 n.host ∧ p.protocol = .icmp ∧ p.state = .related ∧ p.reply = true

/-- It asks for its address. -/
def AsksForAddress (n : Network) (p : Packet) : Prop :=
  (p.src = noAddress ∨ p.src = .v4 n.printer) ∧ (p.dst = everyone ∨ p.dst = .v4 n.host)
    ∧ p.protocol = .udp ∧ p.sport = 68 ∧ p.dport = 67

def May (n : Network) (p : Packet) : Prop := Answers n p ∨ ReportsError n p ∨ AsksForAddress n p

instance : Decidable (Answers n p) := by unfold Answers; infer_instance
instance : Decidable (ReportsError n p) := by unfold ReportsError; infer_instance
instance : Decidable (AsksForAddress n p) := by unfold AsksForAddress; infer_instance
instance : Decidable (May n p) := by unfold May; infer_instance

/-! ## The chains -/

/-- `udp dport 123` -/
def asksTime (p : Packet) : Prop := p.protocol = .udp ∧ p.dport = 123

instance : Decidable (asksTime p) := by unfold asksTime; infer_instance

/-- `chain first_wall`, the moment a packet arrives. -/
def firstWall (n : Network) (p : Packet) : Verdict :=
  -- iifname != "printer0" accept
  if p.comes ≠ .radio then .accept
  -- ip saddr printer ip daddr host ct state established ct direction reply accept
  else if Answers n p then .accept
  -- ip saddr printer ip daddr host meta l4proto icmp ct state related ct direction reply accept
  else if ReportsError n p then .accept
  -- ip saddr { 0.0.0.0, printer } ip daddr { 255.255.255.255, host } udp sport 68 udp dport 67 accept
  else if AsksForAddress n p then .accept
  -- ip saddr host ip daddr 255.255.255.255 udp sport 67 udp dport 68 drop
  else if p.src = .v4 n.host ∧ p.dst = everyone ∧ p.protocol = .udp ∧ p.sport = 67 ∧ p.dport = 68 then
    .drop none
  -- ip saddr printer ip daddr host tcp sport { services } tcp flags & (syn | ack) != syn drop
  else if p.src = .v4 n.printer ∧ p.dst = .v4 n.host ∧ p.protocol = .tcp ∧ service p.sport
      ∧ ¬(p.syn = true ∧ p.ack = false) then .drop (some .leftovers)
  -- ip daddr @nearby udp dport 123 drop, and the same for ip6
  else if nearby n p.dst ∧ asksTime p then .drop (some .time)
  -- ip daddr @nearby drop, and the same for ip6
  else if nearby n p.dst then .drop (some .nearby)
  -- ip daddr host udp dport 123 drop
  else if p.dst = .v4 n.host ∧ asksTime p then .drop (some .time)
  -- ip daddr @home drop, and the same for ip6
  else if home p.dst then .drop (some .home)
  -- drop
  else .drop (some .internet)

/-- `chain into_host`: what a program on the server would get. -/
def intoHost (n : Network) (p : Packet) : Verdict :=
  if p.comes ≠ .radio then .accept
  else if Answers n p then .accept
  else if ReportsError n p then .accept
  else if AsksForAddress n p then .accept
  -- jump caught, drop
  else .drop (some .gotPast)

/-- `chain through_host`: what would go on to somewhere else. -/
def throughHost (p : Packet) : Verdict :=
  -- iifname "printer0" jump caught, drop
  if p.comes = .radio then .drop (some .gotPast)
  -- oifname "printer0" drop
  else if p.leaves = .radio then .drop none
  else .accept

/-- `chain out_of_host`: everything that leaves, whoever sent it. -/
def outOfHost (n : Network) (p : Packet) : Verdict :=
  -- oifname { "lo", "printer0" } accept
  if p.leaves = .loopback ∨ p.leaves = .radio then .accept
  -- ip saddr printer jump caught, drop
  else if p.src = .v4 n.printer then .drop (some .gotPast)
  -- ct original ip saddr printer jump caught, drop
  else if p.beganBy = .v4 n.printer then .drop (some .gotPast)
  else .accept

/-- `chain from_host`: everything that a program on the server sends. -/
def fromHost (n : Network) (p : Packet) : Verdict :=
  -- ip daddr { host, printer, everybody } oifname != { "lo", "printer0" } reject
  if (p.dst = .v4 n.host ∨ p.dst = .v4 n.printer ∨ p.dst = .v4 n.everybody)
      ∧ ¬(p.leaves = .loopback ∨ p.leaves = .radio) then .reject
  -- meta skuid console oifname != { "lo", "printer0" } drop
  else if p.user = some n.console ∧ ¬(p.leaves = .loopback ∨ p.leaves = .radio) then
    .drop (some .serviceOut)
  -- meta skuid console meta l4proto { tcp, udp } th dport 53 drop
  else if p.user = some n.console ∧ (p.protocol = .tcp ∨ p.protocol = .udp) ∧ p.dport = 53 then
    .drop (some .serviceOut)
  -- oifname != "printer0" accept
  else if p.leaves ≠ .radio then .accept
  -- ct state established,related accept
  else if p.state = .established ∨ p.state = .related then .accept
  -- meta skuid console ip daddr printer tcp dport { services } accept
  else if p.user = some n.console ∧ p.dst = .v4 n.printer ∧ p.protocol = .tcp ∧ service p.dport then .accept
  -- ip saddr host udp sport 67 udp dport 68 accept
  else if p.src = .v4 n.host ∧ p.protocol = .udp ∧ p.sport = 67 ∧ p.dport = 68 then .accept
  -- meta l4proto igmp drop, meta nfproto ipv6 drop, drop
  else if p.protocol = .igmp then .drop none
  else match p.src with
    | .v6 _ => .drop none
    | .v4 _ => .drop (some .strangers)

/-! ## The way of a packet from the printer -/

/-- Where the kernel sends it after the first wall. `elsewhere` can only happen if somebody has let this radio
pass packets on. Otherwise the kernel throws them away. -/
inductive Route where
  | here
  | elsewhere
  | nowhere

inductive Fate where
  /-- A program on the server gets it. -/
  | arrives
  /-- It leaves the server again. -/
  | goesOn
  | stopped
  /-- Stopped by the second wall, which is an alarm. -/
  | caught
deriving DecidableEq

def andThen : Verdict → Fate → Fate
  | .accept, next => next
  | .drop (some .gotPast), _ => .caught
  | .drop _, _ => .stopped
  | .reject, _ => .stopped

def fate (first : Packet → Verdict) (route : Packet → Route) (n : Network) (p : Packet) : Fate :=
  andThen (first p) <| match route p with
    | .here => andThen (intoHost n p) .arrives
    | .elsewhere => andThen (throughHost p) (andThen (outOfHost n p) .goesOn)
    | .nowhere => .stopped

/-- The first wall lets in what the printer may send, and nothing else. -/
theorem first_wall (radio : p.comes = .radio) : firstWall n p = .accept ↔ May n p := by
  unfold firstWall May
  grind

/-- So does the last chain before a program on the server gets it. The rest is an alarm. -/
theorem into_host (radio : p.comes = .radio) :
    intoHost n p = if May n p then .accept else .drop (some .gotPast) := by
  unfold intoHost May
  grind

/-- What becomes of a packet from the radio, in one table. -/
theorem fate_of (radio : p.comes = .radio) (first : Packet → Verdict) (route : Packet → Route) :
    fate first route n p = match first p, route p with
      | .accept, .here => if May n p then .arrives else .caught
      | .accept, .elsewhere => .caught
      | .drop (some .gotPast), _ => .caught
      | _, _ => .stopped := by
  unfold fate
  rw [into_host radio]
  cases first p with
  | accept => cases route p <;> grind [andThen, throughHost]
  | drop counted => cases counted with
    | none => rfl
    | some counter => cases counter <;> rfl
  | reject => rfl

/-- The second wall lets in the same as the first one, whatever that one does: also if it is empty. -/
theorem second_wall (radio : p.comes = .radio) (first : Packet → Verdict) (route : Packet → Route)
    (arrives : fate first route n p = .arrives) : May n p := by
  grind [fate_of radio first route (n := n)]

/-- And nothing from the printer ever leaves the server again. -/
theorem nothing_goes_on (radio : p.comes = .radio) (first : Packet → Verdict) (route : Packet → Route) :
    fate first route n p ≠ .goesOn := by
  grind [fate_of radio first route (n := n)]

/-- The first packet that finds a hole in the first wall is stopped, and it is an alarm. The only exception is
one that the kernel throws away by itself. -/
theorem a_hole_is_found (radio : p.comes = .radio) (hole : first p = .accept) (mayNot : ¬May n p)
    (route : Packet → Route) (goes : route p ≠ .nowhere) : fate first route n p = .caught := by
  grind [fate_of radio first route (n := n), Route]

/-- A first wall that is whole never causes an alarm, as long as the kernel knows the server's own address. -/
theorem no_false_alarm (radio : p.comes = .radio)
    (own : p.dst = .v4 n.host ∨ p.dst = everyone → route p ≠ .elsewhere) :
    fate (firstWall n) route n p ≠ .caught := by
  rw [fate_of radio]
  have counts : firstWall n p ≠ .drop (some .gotPast) := by grind [firstWall]
  have stays : firstWall n p = .accept → May n p ∧ route p ≠ .elsewhere := fun accepted => by
    have may := (first_wall radio).mp accepted
    refine ⟨may, own ?_⟩
    rcases may with h | h | h
    · exact .inl h.2.1
    · exact .inl h.2.1
    · exact h.2.1.symm
  repeat' split
  all_goals simp_all

/-! ## The other direction -/

/-- Nobody reaches the printer through the server: not from the network at home, and not from a VPN. -/
theorem nobody_gets_through (leaves : p.leaves = .radio) : throughHost p ≠ .accept := by
  grind [throughHost]

/-- On the server itself only the console begins to talk to the printer, and only on the ports that it needs.
Besides that there are the answers to the printer's question for its address. -/
theorem only_the_console_begins (leaves : p.leaves = .radio) (accepted : fromHost n p = .accept) :
    (p.state = .established ∨ p.state = .related)
      ∨ (p.user = some n.console ∧ p.dst = .v4 n.printer ∧ p.protocol = .tcp ∧ service p.dport)
      ∨ (p.src = .v4 n.host ∧ p.protocol = .udp ∧ p.sport = 67 ∧ p.dport = 68) := by
  grind [fromHost]

/-- What the console sends stays on the server, or goes to the radio. -/
theorem the_console_stays (console : p.user = some n.console) (accepted : fromHost n p = .accept) :
    p.leaves = .loopback ∨ p.leaves = .radio := by
  grind [fromHost]

/-- It cannot ask a name server either. The one on the server would pass the question on to the internet. -/
theorem the_console_asks_no_name_server (console : p.user = some n.console)
    (asks : p.protocol = .tcp ∨ p.protocol = .udp) (port : p.dport = 53) : fromHost n p ≠ .accept := by
  grind [fromHost]

/-- While the Wi-Fi is off, nothing that is meant for the printer's network goes to the router at home. -/
theorem nothing_goes_astray (accepted : fromHost n p = .accept)
    (meant : p.dst = .v4 n.host ∨ p.dst = .v4 n.printer ∨ p.dst = .v4 n.everybody) :
    p.leaves = .loopback ∨ p.leaves = .radio := by
  grind [fromHost]

/-- And it is not taken for a try to get out, which would end the watcher over and over. -/
theorem looking_for_the_printer_is_no_escape (dst : p.dst = .v4 n.printer) (port : service p.dport) :
    fromHost n p ≠ .drop (some .serviceOut) := by
  grind [fromHost, service]

/-- What the server's own programs send never causes an alarm. Nobody on it uses the printer's address, and an
answer to the printer goes to the printer. -/
theorem no_alarm_of_its_own (honest : p.src ≠ .v4 n.printer)
    (answer : p.beganBy = .v4 n.printer → p.dst = .v4 n.printer) (accepted : fromHost n p = .accept) :
    outOfHost n p = .accept := by
  grind [outOfHost, nothing_goes_astray accepted]

/-! ## What the app says about a try -/

/-- An address has 32 bits, or 128. -/
def Address.Fits : Address → Prop
  | .v4 a => a < 2 ^ 32
  | .v6 a => a < 2 ^ 128

/-- `nearby` in `crates/guard/src/table.rs`. Rust looks at the first bytes of the address, or at some
of their bits. -/
def looksNearby (n : Network) : Address → Bool
  | .v4 a => a / 2 ^ 24 == 0 || (a / 2 ^ 24 == 169 && a / 2 ^ 16 % 256 == 254) || a == n.everybody
      || (224 ≤ a / 2 ^ 24 && a / 2 ^ 24 ≤ 239) || a == 2 ^ 32 - 1
  | .v6 a => a / 2 ^ 118 == 0xfe80 / 2 ^ 6 || a / 2 ^ 120 == 0xff

/-- `home` in the same place. -/
def looksHome : Address → Bool
  | .v4 a => a / 2 ^ 24 == 10 || (a / 2 ^ 24 == 172 && 16 ≤ a / 2 ^ 16 % 256 && a / 2 ^ 16 % 256 ≤ 31)
      || (a / 2 ^ 24 == 192 && a / 2 ^ 16 % 256 == 168) || a / 2 ^ 24 == 127
      || (a / 2 ^ 24 == 100 && a / 2 ^ 16 % 256 / 2 ^ 6 == 1)
  | .v6 a => a / 2 ^ 121 == 0xfc / 2

/-- `Network::kind`, from which the app has the kind of each try. -/
def kind (n : Network) (to : Address) (asksTime : Bool) : Counter :=
  if asksTime && (looksNearby n to || to == .v4 n.host) then .time
  else if looksNearby n to then .nearby
  else if looksHome to then .home
  else .internet

theorem looks_nearby (fits : to.Fits) : looksNearby n to = decide (nearby n to) := by
  cases to <;> simp only [Address.Fits] at fits <;> rw [Bool.eq_iff_iff]
    <;> simp [looksNearby, nearby, within] <;> omega

theorem looks_home (fits : to.Fits) : looksHome to = decide (home to) := by
  cases to <;> simp only [Address.Fits] at fits <;> rw [Bool.eq_iff_iff]
    <;> simp [looksHome, home, within] <;> omega

/-- Each try in the app's list has the kind that the rules have counted it as. -/
theorem every_try_has_its_kind (fits : p.dst.Fits) (dropped : firstWall n p = .drop (some counter))
    (isTry : counter ≠ .leftovers) : kind n p.dst (asksTime p) = counter := by
  unfold kind
  rw [looks_nearby fits, looks_home fits]
  grind [firstWall]

end Walls

#print axioms Walls.first_wall
#print axioms Walls.second_wall
#print axioms Walls.nothing_goes_on
#print axioms Walls.a_hole_is_found
#print axioms Walls.no_false_alarm
#print axioms Walls.nobody_gets_through
#print axioms Walls.only_the_console_begins
#print axioms Walls.the_console_stays
#print axioms Walls.the_console_asks_no_name_server
#print axioms Walls.nothing_goes_astray
#print axioms Walls.looking_for_the_printer_is_no_escape
#print axioms Walls.no_alarm_of_its_own
#print axioms Walls.every_try_has_its_kind
