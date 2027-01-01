-- Count executed instructions in the same decoded model. A skipped byte
-- range is traversed by the interpreter but costs no machine instructions.
namespace Loop

def countRun : List Inst → CPU → Except Stop CPU × Nat
  | [], s => (.ok s, 0)
  | i :: rest, s =>
    let cost := if s.skip = 0 then 1 else 0
    match step s i with
    | .error stop => (.error stop, cost)
    | .ok t =>
      let next := countRun rest t
      (next.1, cost + next.2)

theorem countRunCorrect (code : List Inst) (s : CPU) :
    (countRun code s).1 = run code s := by
  induction code generalizing s with
  | nil => rfl
  | cons i rest ih =>
    cases h : step s i <;> simp only [countRun, run, h, ih]

-- E9 at the cycle boundary is not a member of the decoded forward lists.
-- It executes only on a taken back edge.
def countTurn (code : Code) (s : CPU) : Except Stop CPU × Nat :=
  let round := countRun code.cycle s
  match round.1 with
  | .error stop => (.error stop, round.2)
  | .ok t =>
    if t.skip = 0 then (.ok t, round.2 + 1)
    else if t.skip < 5 then (.error .invalid, round.2)
    else
      let last := countRun code.exit {t with skip := t.skip - 5}
      let out := match last.1 with
        | .error stop => Except.error stop
        | .ok _ => Except.error Stop.invalid
      (out, round.2 + last.2)

theorem countTurnCorrect (code : Code) (s : CPU) :
    (countTurn code s).1 = machineTurn code s := by
  simp only [countTurn, machineTurn, countRunCorrect, transfer]
  cases run code.cycle s with
  | error => rfl
  | ok t =>
    by_cases back : t.skip = 0
    · simp [back]
    · by_cases short : t.skip < 5
      · simp [back, short]
      · cases last : run code.exit {t with skip := t.skip - 5} <;>
          simp only [if_neg back, if_neg short, last]

def countVisits (code : Code) : Nat → Except Stop CPU → Option Stop × Nat
  | _, .error stop => (some stop, 0)
  | 0, .ok _ => (none, 0)
  | n + 1, .ok s =>
    let first := countTurn code s
    let rest := countVisits code n first.1
    (rest.1, first.2 + rest.2)

theorem countVisitsCorrect (code : Code) (n : Nat) (state : Except Stop CPU) :
    (countVisits code n state).1 = observe (machineTurn code) n state := by
  induction n generalizing state with
  | zero => cases state <;> rfl
  | succ n ih =>
    cases state <;> simp only [countVisits, observe, ih, countTurnCorrect]

def countObject (f : Function) (text : List Nat) (s : CPU) (n : Nat) : Option Stop × Nat :=
  match decodeAt text (span (compile f).entry) (span (compile f).cycle) with
  | none => (some .invalid, 0)
  | some code =>
    let first := countRun code.entry s
    let rest := countVisits code n first.1
    (rest.1, first.2 + rest.2)

theorem countCorrect (f : Function) (text : List Nat) (s : CPU) (n : Nat) :
    (countObject f text s n).1 = runObject f text s n := by
  unfold countObject runObject execute
  cases decodeAt text (span (compile f).entry) (span (compile f).cycle) <;>
    simp only [countRunCorrect, countVisitsCorrect]

-- Once execution has stopped, extra visits change neither the result nor the cost.
private theorem visitsStable (code : Code) (n k : Nat) (s : Except Stop CPU)
    (stop : (countVisits code n s).1 ≠ none) :
    countVisits code (n + k) s = countVisits code n s := by
  induction n generalizing s with
  | zero => cases s <;> simp [countVisits] at *
  | succ n ih =>
    cases s with
    | error => simp [countVisits]
    | ok t =>
      simp only [countVisits] at stop
      rw [Nat.succ_add]
      simp only [countVisits, ih _ stop]

theorem countStable (f : Function) (text : List Nat) (n k : Nat) (s : CPU)
    (stop : (countObject f text s n).1 ≠ none) :
    countObject f text s (n + k) = countObject f text s n := by
  simp only [countObject] at *
  cases h : decodeAt text (span (compile f).entry) (span (compile f).cycle) with
  | none => rfl
  | some code =>
    simp only [h] at stop
    simp only [visitsStable code n k _ stop]

theorem countRunBound (code : List Inst) (s : CPU) :
    (countRun code s).2 ≤ code.length := by
  induction code generalizing s with
  | nil => exact Nat.le_refl _
  | cons i rest ih =>
    have cost : (if s.skip = 0 then 1 else 0 : Nat) ≤ 1 := by split <;> decide
    cases h : step s i with
    | error => simp only [countRun, h, List.length_cons]; omega
    | ok t =>
      have := ih t
      simp only [countRun, h, List.length_cons]
      omega

-- A transition can charge a back jump or part of the exit, never both.
theorem countTurnBound (code : Code) (s : CPU) :
    (countTurn code s).2 ≤ code.cycle.length +
      match (countTurn code s).1 with
      | .ok _ => 1
      | .error _ => code.exit.length := by
  have round := countRunBound code.cycle s
  simp only [countTurn]
  cases (countRun code.cycle s).1 with
  | error => exact Nat.le_trans round (Nat.le_add_right _ _)
  | ok t =>
    by_cases back : t.skip = 0
    · simp only [if_pos back]
      omega
    · by_cases short : t.skip < 5
      · simp only [if_neg back, if_pos short]
        omega
      · have last := countRunBound code.exit {t with skip := t.skip - 5}
        simp only [if_neg back, if_neg short]
        cases (countRun code.exit {t with skip := t.skip - 5}).1 <;>
          exact Nat.add_le_add round last

theorem countVisitsBound (code : Code) (n : Nat) (state : Except Stop CPU) :
    (countVisits code n state).2 ≤ n * (code.cycle.length + 1) + code.exit.length := by
  induction n generalizing state with
  | zero => cases state <;> simp [countVisits]
  | succ n ih =>
    cases state with
    | error => simp [countVisits]
    | ok s =>
      have first := countTurnBound code s
      simp only [countVisits, Nat.succ_mul]
      cases h : (countTurn code s).1 with
      | error =>
        simp only [h] at first
        simp only [countVisits]
        omega
      | ok t =>
        simp only [h] at first
        have := ih (.ok t)
        omega

def Code.stepBound (code : Code) (n : Nat) : Nat :=
  code.entry.length + n * (code.cycle.length + 1) + code.exit.length

theorem countBound (f : Function) (text : List Nat) (code : Code)
    (decoded : decodeAt text (span (compile f).entry) (span (compile f).cycle) = some code)
    (s : CPU) (n : Nat) :
    (countObject f text s n).2 ≤ code.stepBound n := by
  simp only [countObject, decoded, Code.stepBound, Nat.add_assoc]
  exact Nat.add_le_add (countRunBound code.entry s) (countVisitsBound code n _)

-- The natural-number variant supplies a sufficient observation length.
-- Keep the initial state and rank so callers can express the bound in inputs.
theorem returnWithCount {f : Function} {text : List Nat} (proof : Certified f text)
    (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word)
    (entry : conditions a initial.r10 f.pre = some true) :
    ∃ x rank v steps, f.locals.initial a initial.r10 = some x ∧ Visit f a initial.r10 x rank ∧
      countObject f text {initial with args := a, stack := ra :: stack, skip := 0} (rank + 1) =
        (some (.returned v ra stack), steps) ∧
      steps ≤ (compile f).stepBound (rank + 1) ∧ conditions a v f.post = some true := by
  obtain ⟨x, rank, v, init, valid, done, post⟩ :=
    returnWithin proof.1 proof.2.1 a initial ra stack entry
  let s := {initial with args := a, stack := ra :: stack, skip := 0}
  refine ⟨x, rank, v, (countObject f text s (rank + 1)).2, init, valid, ?_,
          countBound f text _ proof.1.1 s (rank + 1), post⟩
  exact Prod.ext ((countCorrect f text s _).trans done) rfl

end Loop
