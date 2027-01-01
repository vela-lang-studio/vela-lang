namespace Calls

-- Locals introduced before the unique call remain live until the outer RET.
inductive Action where
  | bind (id : Nat) (value : Expr)
  | write (id : Nat) (value : Expr)
  | check (test : Expr)

abbrev Prefix := List Action
abbrev Env := Bindings Word
abbrev Slots := Bindings Nat

def Action.reserve (slots : Slots) : Action → Slots
  | .bind id _ => update (raised slots) id 0
  | _ => slots

def Action.words : Action → Nat
  | .bind .. => 1
  | _ => 0

def Action.effect (a : Inputs) (old : Word) (env : Env) : Action → Option Env
  | .bind id value =>
    match env id with
    | some _ => none
    | none => (eval a old value env).map (update env id)
  | .write id value =>
    match env id with
    | none => none
    | some _ => (eval a old value env).map (update env id)
  | .check c => if conditions a old [c] env = some true then some env else none

def Action.code (slots : Slots) : Action → List Inst
  | .bind id value =>
    match slots id with
    | some _ => [.ud2]
    | none => lower value slots ++ [.push]
  | .write id value =>
    match slots id with
    | none => [.ud2]
    | some pos => lower value slots ++ [.writeStack (8 * pos)]
  | .check c => tests [c] slots

def Opened (s : CPU) (n : Nat) (slots : Slots) (tail : List Word)
    (state : Option Env) (out : Except Stop CPU) : Prop :=
  match state with
  | none => out = .error .trap
  | some env => ∃ cells : List Word, ∃ x tmp fl, cells.length = n ∧
    Located env slots cells 0 ∧ Distinct slots ∧
    out = .ok {s with rax := x, r11 := tmp, flags := fl, stack := cells ++ tail, skip := 0}

theorem Action.correct (action : Action) (s : CPU) (ready : s.skip = 0)
    (env : Env) (slots : Slots) (cells tail : List Word)
    (frame : s.stack = cells ++ tail) (layout : Located env slots cells 0)
    (unique : Distinct slots) :
    Opened s (cells.length + action.words) (action.reserve slots) tail
      (action.effect s.args s.r10 env) (run (action.code slots) s) := by
  cases action with
  | check c =>
    have same : Located env slots s.stack tail.length := by rw [frame]; exact layout.attach tail
    have tested := predicatesWith [c] s ready env slots tail.length same
    simp only [Tested] at tested
    simp only [Action.effect, Action.code]
    split at tested
    · rename_i good
      obtain ⟨x, tmp, fl, done⟩ := tested
      rw [if_pos good]
      exact ⟨cells, x, tmp, fl, rfl, layout, unique, by rw [done, frame]⟩
    · rename_i bad
      rw [if_neg bad]
      exact tested
  | bind id value =>
    have loc := layout.live id
    cases atId : slots id with
    | some pos =>
      simp only [atId] at loc
      obtain ⟨_, _, bound, _⟩ := loc
      simp [effect, code, bound, atId, Opened, run, step, ready, perform]
    | none =>
      simp only [atId] at loc
      have e := executeRhs ready frame layout value
      simp only [effect, code, atId, loc, sequence]
      cases ev : eval s.args s.r10 value env with
      | none =>
        simp only [Computed, ev] at e
        simp [Opened, e]
      | some v =>
        simp only [Computed, ev] at e
        obtain ⟨tmp, fl, done⟩ := e
        refine ⟨v :: cells, v, tmp, fl, rfl, layout.bind id v, unique.extend id, ?_⟩
        simp [done, run, step, perform, frame]
  | write id value =>
    have loc := layout.live id
    cases atId : slots id with
    | none =>
      simp only [atId] at loc
      simp [effect, code, loc, atId, Opened, run, step, ready, perform]
    | some pos =>
      simp only [atId, Nat.add_zero] at loc
      obtain ⟨inRange, _, bound, _⟩ := loc
      have e := executeRhs ready frame layout value
      simp only [effect, code, atId, bound, sequence]
      cases ev : eval s.args s.r10 value env with
      | none =>
        simp only [Computed, ev] at e
        simp [Opened, e]
      | some v =>
        simp only [Computed, ev] at e
        obtain ⟨tmp, fl, done⟩ := e
        refine ⟨cells.set pos v, v, tmp, fl, List.length_set ..,
          layout.write unique atId v, unique, ?_⟩
        simp only [done, run]
        rw [writeWithinLocals (s := {s with rax := v, r11 := tmp, flags := fl, skip := 0})
          rfl frame inRange]

def Prefix.runFrom (a : Inputs) (old : Word) : Prefix → Env → Option Env
  | [], env => some env
  | action :: more, env => (action.effect a old env).bind (runFrom a old more)

def Prefix.emit : Prefix → Slots → List Inst
  | [], _ => []
  | action :: more, slots => action.code slots ++ emit more (action.reserve slots)

def Prefix.extend : Prefix → Slots → Slots
  | [], slots => slots
  | action :: more, slots => extend more (action.reserve slots)

def Prefix.locals : Prefix → Nat
  | [] => 0
  | action :: more => action.words + locals more

theorem Prefix.correct (p : Prefix) (s : CPU) (ready : s.skip = 0)
    (env : Env) (slots : Slots) (cells tail : List Word)
    (frame : s.stack = cells ++ tail) (layout : Located env slots cells 0)
    (unique : Distinct slots) :
    Opened s (cells.length + p.locals) (p.extend slots) tail
      (p.runFrom s.args s.r10 env) (run (p.emit slots) s) := by
  induction p generalizing s env slots cells with
  | nil => exact ⟨cells, s.rax, s.r11, s.flags, rfl, layout, unique,
      by rw [← frame, ← ready]; rfl⟩
  | cons action more ih =>
    have h := action.correct s ready env slots cells tail frame layout unique
    rw [runFrom, emit, extend, locals, sequence]
    cases value : action.effect s.args s.r10 env with
    | none =>
      simp only [Opened, value] at h
      simp [Opened, h]
    | some env' =>
      simp only [Opened, value] at h
      obtain ⟨cells', x, tmp, fl, size, loc, distinct, success⟩ := h
      let next := {s with rax := x, r11 := tmp, flags := fl,
                          stack := cells' ++ tail, skip := 0}
      have h := ih next rfl env' _ cells' rfl loc distinct
      rw [size, Nat.add_assoc] at h
      simp only [success, Option.bind_eq_bind, Option.bind]
      cases last : runFrom s.args s.r10 more env' with
      | none => simp only [Opened, next, last] at h; exact h
      | some final =>
        simp only [Opened, next, last] at h
        obtain ⟨words, y, scratch, flags, len, live, diff, done⟩ := h
        exact ⟨words, y, scratch, flags, len, live, diff, done⟩

-- An odd count of live locals needs one extra padding word below the locals.
def Prefix.slots (p : Prefix) := p.extend (fun _ => none)
def Prefix.depth (p : Prefix) := p.locals % 2 + p.locals
def Prefix.enter (p : Prefix) :=
  List.replicate (p.locals % 2) Inst.push ++ p.emit (fun _ => none)

def Prefix.evaluate (p : Prefix) (a : Inputs) (old : Word) : Option Env :=
  p.runFrom a old (fun _ => none)

@[simp] theorem Prefix.evaluateNil (a : Inputs) (old : Word) :
    Prefix.evaluate [] a old = some (fun _ => none) := rfl

theorem Prefix.entry (p : Prefix) (s : CPU) (ready : s.skip = 0) :
    Opened s p.depth p.slots s.stack (p.evaluate s.args s.r10) (run p.enter s) := by
  let pad := List.replicate (p.locals % 2) s.rax
  let next := {s with stack := pad ++ s.stack}
  have fill : run (List.replicate (p.locals % 2) Inst.push) s = .ok next := by
    simp only [next, pad]
    have cases : p.locals % 2 = 0 ∨ p.locals % 2 = 1 := by omega
    rcases cases with h | h <;> simp [h, run, step, ready, perform]
    rw [← ready]
  have h := p.correct next ready (fun _ => none) (fun _ => none) pad s.stack rfl
    ⟨Nat.zero_le _, fun _ => rfl⟩ (by simp [Distinct])
  simp only [next, pad, List.length_replicate] at h
  rw [enter, sequence, fill]
  unfold evaluate
  cases ev : runFrom s.args s.r10 p (fun _ => none) with
  | none => simp only [Opened, ev] at h; exact h
  | some env =>
    simp only [Opened, ev] at h
    obtain ⟨cells, x, tmp, fl, size, loc, distinct, success⟩ := h
    exact ⟨cells, x, tmp, fl, size, loc, distinct, success⟩

def Action.bytes : Action → Nat
  | .bind _ e | .write _ e => 8 + 28 * e.nodes
  | .check e => 28 * conditionNodes [e]

def Prefix.bytes : Prefix → Nat
  | [] => 0
  | action :: more => action.bytes + bytes more

theorem Prefix.spanEmit (p : Prefix) (slots : Slots) :
    span (p.emit slots) ≤ p.bytes := by
  induction p generalizing slots with
  | nil => exact Nat.le_refl 0
  | cons action more ih =>
    rw [emit, spanAppend, bytes]
    apply Nat.add_le_add _ (ih _)
    cases action with
    | check e => exact spanTests [e] slots
    | bind id value | write id value =>
      have size := spanExpression value slots
      simp only [Action.code, Action.bytes]
      split <;> simp only [spanAppend, span, Inst.width] <;> omega

theorem Prefix.spanEnter (p : Prefix) : span p.enter ≤ p.locals % 2 + p.bytes := by
  rw [enter, spanAppend]
  apply Nat.add_le_add _ (p.spanEmit _)
  have cases : p.locals % 2 = 0 ∨ p.locals % 2 = 1 := by omega
  rcases cases with h | h <;> simp [h, span, Inst.width]

theorem Prefix.depthSpan (p : Prefix) : p.depth ≤ span p.enter := by
  have live (xs : Prefix) (slots : Slots) : xs.locals ≤ span (xs.emit slots) := by
    induction xs generalizing slots with
    | nil => exact Nat.le_refl 0
    | cons action more ih =>
      rw [locals, emit, spanAppend]
      apply Nat.add_le_add _ (ih _)
      cases action with
      | write | check => exact Nat.zero_le _
      | bind id value =>
        simp only [Action.code, Action.words]
        split <;> simp only [spanAppend, span, Inst.width] <;> omega
  rw [depth, enter, spanAppend]
  apply Nat.add_le_add _ (live p _)
  have cases : p.locals % 2 = 0 ∨ p.locals % 2 = 1 := by omega
  rcases cases with h | h <;> simp [h, span, Inst.width]

-- A resumed block can mutate live locals. Only their count and the underlying
-- caller frame matter once control is about to leave their scope.
theorem releaseAfterBlock {s slots n tail expected code}
    (h : Completed s false slots n tail expected (run code s)) :
    Computed {s with stack := tail} expected.value
      (run (code ++ Stack.release n) s) := by
  rw [sequence]
  cases expected with
  | next =>
    simp only [Completed, Bool.false_eq_true, if_false] at h
    simp only [h, Exit.value, Computed]
  | stop v =>
    cases v with
    | none => simp only [Completed] at h; simp only [h, Exit.value, Computed]
    | some value =>
      obtain ⟨cells, tmp, fl, size, done⟩ := h
      let next := {s with rax := value, r11 := tmp, flags := fl, skip := 0, stack := cells ++ tail}
      obtain ⟨scratch, released⟩ := Stack.releaseCorrect next cells tail rfl rfl
      rw [size] at released
      exact ⟨scratch, fl, by rw [done]; exact released⟩

end Calls
