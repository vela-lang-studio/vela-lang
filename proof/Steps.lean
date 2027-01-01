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

end Loop
