/-!
# Counting on when the rules are loaded again

The kernel counts the stopped packets, and it begins at zero whenever the rules are loaded. The service adds
up what came between two looks. A lower number than before tells it that the counting began again. But the
number can also have passed the old one by the time of the next look, and then something is missing from the
sum. So each look also says from which loading its number is.

The app shows four such counters. Each of them is added up in the same way.
-/

namespace Counts

inductive Step where
  /-- The kernel stops one more packet. -/
  | packet
  /-- The rules are loaded again. -/
  | load
  /-- The service hears the number. -/
  | look

/-- What the service keeps. -/
structure Tally where
  total : Nat := 0
  /-- The number at the last look, and the loading it was from. -/
  before : Nat := 0
  loading : Nat := 0

/-- What there really is, and the tally. -/
structure World where
  loading : Nat := 0
  number : Nat := 0
  /-- All packets that were ever stopped. -/
  truth : Nat := 0
  /-- Those that were counted after the last look before the rules were loaded again. -/
  missed : Nat := 0
  tally : Tally := {}

/-- How much a look adds. -/
def added (tally : Tally) (loading number : Nat) : Nat :=
  if loading = tally.loading then number - tally.before else number

def step (world : World) : Step → World
  | .packet => { world with number := world.number + 1, truth := world.truth + 1 }
  | .load => { world with
      loading := world.loading + 1
      number := 0
      missed := world.missed + added world.tally world.loading world.number }
  | .look => { world with tally :=
      { total := world.tally.total + added world.tally world.loading world.number
        before := world.number
        loading := world.loading } }

def run (steps : List Step) : World := steps.foldl step {}

/-- What the service would hear if it looked now. -/
def World.unheard (world : World) : Nat := added world.tally world.loading world.number

/-- No loading comes back, and in one loading the number only grows. -/
structure Sound (world : World) : Prop where
  loading : world.tally.loading ≤ world.loading
  before : world.loading = world.tally.loading → world.tally.before ≤ world.number
  sum : world.tally.total + world.missed + world.unheard = world.truth

theorem sound_step (sound : Sound world) (one : Step) : Sound (step world one) := by
  obtain ⟨loading, before, sum⟩ := sound
  cases one <;> constructor <;> grind [step, World.unheard, added]

theorem sound_run (steps : List Step) : Sound (run steps) := by
  suffices ∀ world, Sound world → Sound (steps.foldl step world) from
    this {} ⟨by simp, by simp, by simp [World.unheard, added]⟩
  induction steps with
  | nil => exact fun _ sound => sound
  | cons one rest rest_sound => exact fun _ sound => rest_sound _ (sound_step sound one)

/-- The sum is never too high. What is missing from it came after the last look before a loading, or has not
been looked at yet. -/
theorem nothing_twice (steps : List Step) :
    (run steps).tally.total + (run steps).missed + (run steps).unheard = (run steps).truth :=
  (sound_run steps).sum

/-- Every loading comes right after a look, as in the deployment. -/
def LooksFirst : List Step → Prop
  | [] => True
  | .load :: _ => False
  | .look :: .load :: rest => LooksFirst rest
  | _ :: rest => LooksFirst rest

theorem nothing_missed (steps : List Step) (first : LooksFirst steps) : (run steps).missed = 0 := by
  suffices ∀ world, world.missed = 0 → (steps.foldl step world).missed = 0 from this {} rfl
  fun_induction LooksFirst steps with
  | case1 => exact fun _ none => none
  | case2 => exact first.elim
  | case3 rest more => exact fun _ none => more first _ (by simp [step, added, none])
  | case4 one rest load _ more =>
    refine fun _ none => more first _ ?_
    cases one with
    | packet => exact none
    | load => exact absurd rfl load
    | look => exact none

/-- So with a look right before every loading, the sum is exact after each look. -/
theorem exact (steps : List Step) (first : LooksFirst steps) :
    (run (steps ++ [.look])).tally.total = (run steps).truth := by
  have sum := nothing_twice steps
  have missed := nothing_missed steps first
  simp only [run, List.foldl_append, List.foldl_cons, List.foldl_nil, step] at *
  simp only [World.unheard] at sum
  omega

/-! ## With the number alone -/

/-- A lower number means that the counting began again. -/
def addedByNumber (before number : Nat) : Nat := if before ≤ number then number - before else number

/-- The sum, and the kernel's number, without the loadings. -/
def runByNumber (steps : List Step) : Nat :=
  (steps.foldl (init := (0, 0, 0)) fun (total, before, number) one => match one with
    | .packet => (total, before, number + 1)
    | .load => (total, before, 0)
    | .look => (total + addedByNumber before number, number, number)).1

/-- One packet, a look, the rules are loaded again, and two more packets before the next look: the sum says
two, and there were three. -/
theorem the_number_is_not_enough : ∃ steps, LooksFirst steps ∧ runByNumber (steps ++ [.look]) < (run steps).truth :=
  ⟨[.packet, .look, .load, .packet, .packet], by simp [LooksFirst], by decide⟩

end Counts

#print axioms Counts.nothing_twice
#print axioms Counts.exact
#print axioms Counts.the_number_is_not_enough
