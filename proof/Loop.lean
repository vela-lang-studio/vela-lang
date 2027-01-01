-- Included after Compiler.lean in certificates containing one backward edge.
namespace Loop

-- Values follow declaration order. One binding has type Word, then each
-- new binding extends the tuple. Stack order is defined separately.
inductive Locals where
  | first (id : Nat) (init : Expr)
  | more (previous : Locals) (id : Nat) (init : Expr)

def single (id : Nat) (x : α) : Bindings α := update (fun _ => none) id x

namespace Locals

@[simp] def Values : Locals → Type
  | .first _ _ => Word
  | .more previous _ _ => previous.Values × Word

@[simp] def view : (l : Locals) → l.Values → Bindings Word
  | .first id _, x => single id x
  | .more previous id _, x => update (previous.view x.1) id x.2

@[simp] def initial (a : Inputs) (old : Word) : (l : Locals) → Option l.Values
  | .first _ e => eval a old e
  | .more previous _ e => do
    let x ← previous.initial a old
    let v ← eval a old e (previous.view x)
    pure (x, v)

@[simp] def write (id : Nat) (v : Word) : (l : Locals) → l.Values → Option l.Values
  | .first key _, _ => if id = key then some v else none
  | .more previous key _, x =>
    if id = key then some (x.1, v)
    else (previous.write id v x.1).map fun y => (y, x.2)

-- A branch has a single continuation regardless of the selected arm.
inductive Stores where
  | done
  | write (id : Nat) (value : Expr) (next : Stores)
  | choose (test : Expr) (yes no next : Stores)

@[simp] def change (l : Locals) (a : Inputs) (old : Word) : Stores → l.Values → Option l.Values
  | .done, x => some x
  | .write id e rest, x => do
    let v ← eval a old e (l.view x)
    let y ← l.write id v x
    l.change a old rest y
  | .choose c yes no next, x => do
    let v ← eval a old c (l.view x)
    (if v.toInt = 0 then l.change a old no x else l.change a old yes x).bind
      (l.change a old next)

def count : Locals → Nat
  | .first _ _ => 1
  | .more previous _ _ => previous.count + 1

def slots : Locals → Bindings Nat
  | .first id _ => single id 0
  | .more previous id _ => update (raised previous.slots) id 0

def cells : (l : Locals) → l.Values → List Word
  | .first _ _, x => [x]
  | .more previous _ _, x => x.2 :: previous.cells x.1

theorem cellCount (l : Locals) (x : l.Values) : (l.cells x).length = l.count := by
  induction l with
  | first => rfl
  | more previous id e ih => simp [cells, count, ih]

theorem distinct (l : Locals) : Distinct l.slots := by
  induction l with
  | first id =>
    intro i j p hi hj
    by_cases left : i = id <;> by_cases right : j = id <;>
      simp_all [slots, single, update]
  | more previous id e ih => exact ih.extend id

-- Source-level assignment updates exactly one name. Its concrete write
-- below uses an independently computed position in the reversed frame.
theorem writeView (l : Locals) (x y : l.Values) (id : Nat) (v : Word)
    (written : l.write id v x = some y) :
    l.view y = update (l.view x) id v := by
  induction l with
  | first key =>
    by_cases eq : id = key
    · subst id
      simp only [write, if_true, Option.some.injEq] at written
      subst y
      funext j
      by_cases h : j = key <;> simp [single, update, h]
    · simp [eq] at written
  | more previous key e ih =>
    by_cases eq : id = key
    · subst id
      simp only [write, if_true, Option.some.injEq] at written
      subst y
      funext j
      by_cases h : j = key <;> simp [update, h]
    · cases wrote : previous.write id v x.1 with
      | none => simp [eq, wrote] at written
      | some z =>
        simp [eq, wrote] at written
        subst y
        simp only [view, ih x.1 z wrote]
        funext j
        by_cases h : j = id
        · subst j
          simp [update, eq]
        · simp [update, h]

theorem layout (l : Locals) (x : l.Values) :
    Located (l.view x) l.slots (l.cells x) 0 := by
  induction l with
  | first id =>
    refine ⟨by simp [cells], ?_⟩
    intro name
    by_cases h : name = id <;> simp [slots, single, update, cells, h]
  | more previous id e ih => exact (ih x.1).bind id x.2

theorem writeAt (l : Locals) (x : l.Values) (id : Nat) (v : Word) :
    match l.slots id with
    | none => l.write id v x = none
    | some p => p < (l.cells x).length ∧
        ∃ y, l.write id v x = some y ∧ l.cells y = (l.cells x).set p v := by
  induction l with
  | first key =>
    by_cases eq : id = key <;> simp [slots, single, update, cells, eq]
  | more previous key e ih =>
    by_cases eq : id = key
    · simp [slots, update, cells, eq]
    · simp only [slots, update, raised, cells, write, if_neg eq]
      specialize ih x.1
      cases hit : previous.slots id with
      | none => simp [hit] at ih; simp [ih]
      | some pos =>
        simp only [hit] at ih
        obtain ⟨inRange, y, wrote, kept⟩ := ih
        simp [inRange, wrote, kept]

def load : Locals → List Inst
  | .first _ e => lower e ++ [.push]
  | .more previous _ e => previous.load ++ lower e previous.slots ++ [.push]

def stores (l : Locals) : Stores → List Inst
  | .done => []
  | .write id e rest => lower e l.slots ++
    (match l.slots id with
     | none => [.ud2]
     | some p => .writeStack (8 * p) :: l.stores rest)
  | .choose c yes no next =>
    lower c l.slots ++ branch (l.stores yes) (l.stores no) ++ l.stores next

def Established (l : Locals) (s : CPU) (tail : List Word) :
    Option l.Values → Except Stop CPU → Prop
  | none, out => out = .error .trap
  | some x, out => ∃ r tmp fl, out = .ok {s with
      rax := r, r11 := tmp, flags := fl, skip := 0, stack := l.cells x ++ tail}

theorem loadCorrect (l : Locals) (s : CPU) (ready : s.skip = 0) :
    l.Established s s.stack (l.initial s.args s.r10) (run l.load s) := by
  induction l with
  | first id e =>
    have init := expression e s ready
    rw [initial, load, sequence]
    cases ev : eval s.args s.r10 e with
    | none =>
      simp only [ev, Computed] at init
      simp only [Established, init]
    | some v =>
      simp only [ev, Computed] at init
      obtain ⟨tmp, fl, done⟩ := init
      exact ⟨v, tmp, fl, by rw [done]; rfl⟩
  | more previous id e ih =>
    rw [initial, load, sequence, sequence]
    cases init : previous.initial s.args s.r10 with
    | none =>
      simp only [init, Established] at ih
      simp only [ih, Option.bind_eq_bind, Option.bind, Established]
    | some x =>
      simp only [init, Established] at ih
      obtain ⟨r, tmp, fl, loaded⟩ := ih
      let t := {s with rax := r, r11 := tmp, flags := fl, skip := 0,
                          stack := previous.cells x ++ s.stack}
      have next := executeRhs (s := t) (tail := s.stack) rfl rfl (previous.layout x) e
      simp only [t] at next
      simp only [loaded, Option.bind_eq_bind, Option.bind]
      cases ev : eval s.args s.r10 e (previous.view x) with
      | none =>
        simp only [ev, Computed] at next
        simp only [next, Established]
      | some v =>
        simp only [ev, Computed] at next
        obtain ⟨tmp', fl', done⟩ := next
        exact ⟨v, tmp', fl', by rw [done]; rfl⟩

theorem Established.past {l : Locals} {s tail result yes}
    (h : l.Established s tail result (run yes s)) (no : List Inst) :
    l.Established s tail result (run ((yes ++ [.jump (span no)]) ++ no) s) := by
  rw [sequence, sequence]
  cases result with
  | none =>
    simp only [Established] at h
    simp only [h, Established]
  | some y =>
    obtain ⟨r, tmp, fl, done⟩ := h
    refine ⟨r, tmp, fl, ?_⟩
    simp only [done, run, step, if_true, perform]
    exact skipping no {s with rax := r, r11 := tmp, flags := fl, stack := l.cells y ++ tail}

theorem storesCorrect (l : Locals) (writes : Stores) (s : CPU) (tail : List Word)
    (x : l.Values) (ready : s.skip = 0) (stack : s.stack = l.cells x ++ tail) :
    l.Established s tail (l.change s.args s.r10 writes x) (run (l.stores writes) s) := by
  induction writes generalizing x s with
  | done => exact ⟨s.rax, s.r11, s.flags, by rw [← stack, ← ready]; rfl⟩
  | write id e rest ih =>
    have rhs := executeRhs ready stack (l.layout x) e
    rw [change, stores, sequence]
    cases ev : eval s.args s.r10 e (l.view x) with
    | none =>
      simp only [ev, Computed] at rhs
      simp only [rhs, Option.bind_eq_bind, Option.bind, Established]
    | some v =>
      simp only [ev, Computed] at rhs
      obtain ⟨tmp, fl, done⟩ := rhs
      have place := l.writeAt x id v
      simp only [done, Option.bind_eq_bind, Option.bind]
      cases found : l.slots id with
      | none =>
        simp only [found] at place
        simp only [place, Established, run, step, if_true, perform]
      | some p =>
        simp only [found] at place
        obtain ⟨inRange, y, wrote, kept⟩ := place
        simp only [wrote, run]
        rw [writeWithinLocals (s := {s with rax := v, r11 := tmp, flags := fl, skip := 0})
          rfl stack inRange]
        let t := {s with rax := v, r11 := tmp, flags := fl, skip := 0,
                           stack := (l.cells x).set p v ++ tail}
        exact ih t y rfl (by simp [t, kept])
  | choose c yes no next ihy ihn ihnext =>
    have rhs := executeRhs ready stack (l.layout x) c
    rw [change, stores, sequence, sequence]
    cases ev : eval s.args s.r10 c (l.view x) with
    | none =>
      simp only [ev, Computed] at rhs
      simp only [rhs, Option.bind_eq_bind, Option.bind, Established]
    | some v =>
      simp only [ev, Computed] at rhs
      obtain ⟨tmp, fl, done⟩ := rhs
      let before := {s with rax := v, r11 := tmp, flags := fl, skip := 0}
      let after := {before with flags := flagsAfter v v.toInt}
      let arm := if v.toInt = 0 then l.change s.args s.r10 no x else l.change s.args s.r10 yes x
      have chosen : l.Established s tail arm
          (run (branch (l.stores yes) (l.stores no)) before) := by
        have zero : (flagsAfter v v.toInt).zero = decide (v.toInt = 0) := rfl
        simp only [arm, before, branch, run, step, if_true, perform, zero]
        by_cases hz : v.toInt = 0
        · simp only [if_pos hz, decide_eq_true hz, if_true]
          have skip := skipping (l.stores yes ++ [.jump (span (l.stores no))]) after
          simp only [after, before] at skip
          rw [sequence, skip]
          exact ihn after x rfl stack
        · simp only [if_neg hz, decide_eq_false hz, Bool.false_eq_true, if_false]
          exact (ihy after x rfl stack).past _
      simp only [done, Option.bind_eq_bind, Option.bind]
      cases changed : arm with
      | none =>
        simp only [changed, Established] at chosen
        simp only [arm, before] at changed chosen
        simp only [changed, chosen, Established]
      | some y =>
        simp only [changed, Established] at chosen
        obtain ⟨r, tmp', fl', selected⟩ := chosen
        simp only [arm, before] at changed selected
        simp only [changed, selected]
        let joined := {s with rax := r, r11 := tmp', flags := fl', skip := 0,
                              stack := l.cells y ++ tail}
        exact ihnext joined y rfl rfl

def release (n : Nat) : List Inst := List.replicate n .popRight

theorem releaseCorrect (s : CPU) (cells tail : List Word)
    (ready : s.skip = 0) (stack : s.stack = cells ++ tail) :
    ∃ tmp, run (release cells.length) s = .ok {s with r11 := tmp, stack := tail} := by
  induction cells generalizing s with
  | nil =>
    simp only [List.nil_append] at stack
    exact ⟨s.r11, by rw [← stack]; rfl⟩
  | cons v rest ih =>
    let t := {s with r11 := v, stack := rest ++ tail}
    obtain ⟨tmp, done⟩ := ih t ready rfl
    refine ⟨tmp, ?_⟩
    simp only [release, List.length_cons, List.replicate_succ, run, step, ready,
      if_true, perform, stack, List.cons_append]
    simpa only [t, ready, release] using done

def initNodes : Locals → Nat
  | .first _ e => e.nodes
  | .more previous _ e => previous.initNodes + e.nodes

def storeBound : Stores → Nat
  | .done => 0
  | .write _ e rest => 8 + 28 * e.nodes + storeBound rest
  | .choose c yes no next =>
    14 + 28 * c.nodes + storeBound yes + storeBound no + storeBound next

theorem reserves (l : Locals) : l.count ≤ pushes l.load := by
  induction l with
  | first => simp [count, load, pushesAppend, pushes, Inst.pushed]
  | more previous id e ih =>
    simp only [count, load, pushesAppend, pushes, Inst.pushed]
    omega

theorem loadBytes (l : Locals) : span l.load ≤ l.count + 28 * l.initNodes := by
  induction l with
  | first id e =>
    have h := spanExpression e (fun _ => none)
    simp only [initNodes, count, load, spanAppend, span, Inst.width]
    omega
  | more previous id e ih =>
    have h := spanExpression e previous.slots
    simp only [initNodes, count, load, spanAppend, span, Inst.width]
    omega

theorem storeBytes (l : Locals) (writes : Stores) :
    span (l.stores writes) ≤ storeBound writes := by
  induction writes with
  | done => simp [stores, span, storeBound]
  | write id e rest ih =>
    have h := spanExpression e l.slots
    cases hit : l.slots id <;>
      simp only [stores, hit, spanAppend, span, Inst.width, storeBound] <;> omega
  | choose c yes no next ihy ihn iht =>
    have test := spanExpression c l.slots
    simp only [stores, storeBound, spanAppend, spanBranch]
    omega

theorem releaseBytes (n : Nat) : span (release n) = 2 * n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [release, List.replicate_succ, span, Inst.width] at ih ⊢
    omega

end Locals

structure Function where
  pre : List Expr
  locals : Locals
  invariants : List Expr
  measure : Expr
  test : Expr
  changes : Locals.Stores
  result : Expr
  post : List Expr

abbrev State (f : Function) := f.locals.Values

def advance : Option α → Except (Option Word) α
  | some x => .ok x
  | none => .error none

def start (f : Function) (a : Inputs) (old : Word) : Except (Option Word) (State f) :=
  if conditions a old f.pre = some true then
    advance (f.locals.initial a old)
  else .error none

def returned (f : Function) (a : Inputs) : Option Word → Option Word
  | none => none
  | some v => if conditions a v f.post = some true then some v else none

def turn (f : Function) (a : Inputs) (old : Word) (x : State f) : Except (Option Word) (State f) :=
  let env := f.locals.view x
  if conditions a old f.invariants env = some true then
    match eval a old f.test env with
    | none => .error none
    | some v =>
      if v.toInt = 0 then .error (returned f a (eval a old f.result env))
      else advance (f.locals.change a old f.changes x)
  else .error none

-- An observation after n visits to the loop header. No result yet is
-- distinct from termination by a trap. Translation quantifies over all n.
def observe (next : α → Except β α) : Nat → Except β α → Option β
  | _, .error stop => some stop
  | 0, .ok _ => none
  | n + 1, .ok x => observe next n (next x)

def meaning (f : Function) (a : Inputs) (old : Word) (n : Nat) : Option (Option Word) :=
  observe (turn f a old) n (start f a old)

structure Code where
  entry : List Inst
  cycle : List Inst
  exit : List Inst

-- Split at two candidate instruction boundaries. Forward-only decoding
-- must consume all three fragments. The sole negative E9 displacement is
-- relative to the end of its own five bytes and must target the cycle start.
def decodeAt (text : List Nat) (entryBytes cycleBytes : Nat) : Option Code := do
  let entry ← decode (text.take entryBytes)
  let rest := text.drop entryBytes
  let cycle ← decode (rest.take cycleBytes)
  let 233 :: a :: b :: c :: d :: tail := rest.drop cycleBytes | none
  if a < 256 ∧ b < 256 ∧ c < 256 ∧ d < 256 ∧ 128 ≤ d ∧
      displacement a b c d + cycleBytes + 5 = 2^32 then
    let exit ← decode tail
    some ⟨entry, cycle, exit⟩
  else none

def transfer (code : Code) (out : Except Stop CPU) : Except Stop CPU :=
  match out with
  | .error e => .error e
  | .ok t =>
    if t.skip = 0 then .ok t
    else if t.skip < 5 then .error .invalid
    else match run code.exit {t with skip := t.skip - 5} with
      | .error e => .error e
      | .ok _ => .error .invalid

def machineTurn (code : Code) (s : CPU) : Except Stop CPU :=
  transfer code (run code.cycle s)

def execute (text : List Nat) (entryBytes cycleBytes : Nat) (s : CPU) (n : Nat) :
    Option Stop :=
  match decodeAt text entryBytes cycleBytes with
  | none => some .invalid
  | some code => observe (machineTurn code) n (run code.entry s)

def changeCode (f : Function) : List Inst := f.locals.stores f.changes

def compile (f : Function) : Code where
  entry := tests f.pre ++ f.locals.load
  cycle := tests f.invariants f.locals.slots ++ lower f.test f.locals.slots ++
    (.test :: .jz (span (changeCode f) + 5) :: changeCode f)
  exit := lower f.result f.locals.slots ++ Locals.release f.locals.count ++ finish f.post

-- A successful back edge preserves argument registers, R10 and the caller's
-- stack. The entire local segment holds the new values in stack order.
def Aligned (f : Function) (s : CPU) (ra : Word) (stack : List Word) :
    Except (Option Word) (State f) → Except Stop CPU → Prop
  | .error e, out => out = .error (observation e ra stack)
  | .ok x, out => ∃ r tmp fl, out = .ok {s with
      rax := r, r11 := tmp, flags := fl, skip := 0, stack := f.locals.cells x ++ ra :: stack}

theorem entryCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack) :
    Aligned f s ra stack (start f s.args s.r10) (run (compile f).entry s) := by
  have checks := predicates f.pre s ready
  simp only [Tested] at checks
  simp only [compile, start, sequence]
  split at checks
  · rename_i passed
    obtain ⟨x, tmp, fl, done⟩ := checks
    let t := {s with rax := x, r11 := tmp, flags := fl, skip := 0}
    have init := f.locals.loadCorrect t rfl
    simp only [t, frame] at init
    simp only [passed, if_true, done, frame]
    cases ev : f.locals.initial s.args s.r10 <;>
      simp only [ev, Locals.Established, advance, Aligned, observation] at init ⊢ <;> exact init
  · rename_i failed
    simp [failed, checks, Aligned, observation]

theorem exitCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (x : State f) (ready : s.skip = 0) (frame : s.stack = f.locals.cells x ++ ra :: stack) :
    run (compile f).exit s = .error (observation
      (returned f s.args (eval s.args s.r10 f.result (f.locals.view x))) ra stack) := by
  have e := executeRhs ready frame (f.locals.layout x) f.result
  simp only [compile, sequence]
  cases ev : eval s.args s.r10 f.result (f.locals.view x) with
  | none =>
    simp only [ev, Computed] at e
    simp only [e, returned, observation]
  | some v =>
    simp only [ev, Computed] at e
    obtain ⟨tmp, fl, done⟩ := e
    let t := {s with rax := v, r11 := tmp, flags := fl, skip := 0}
    obtain ⟨last, popped⟩ := Locals.releaseCorrect t (f.locals.cells x) (ra :: stack) rfl frame
    rw [Locals.cellCount] at popped
    have checks := finish_correct f.post {t with r11 := last, stack := ra :: stack}
      ra stack rfl rfl
    simp only [t] at popped checks
    simp only [done, popped, checks, returned]
    split <;> rfl

theorem changeCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (x : State f) (ready : s.skip = 0) (frame : s.stack = f.locals.cells x ++ ra :: stack) :
    Aligned f s ra stack (advance (f.locals.change s.args s.r10 f.changes x))
      (transfer (compile f) (run (changeCode f) s)) := by
  have writes := f.locals.storesCorrect f.changes s _ x ready frame
  cases ev : f.locals.change s.args s.r10 f.changes x with
  | none =>
    simp only [ev, Locals.Established] at writes
    simp only [advance, changeCode, writes, transfer, Aligned, observation]
  | some y =>
    simp only [ev, Locals.Established] at writes
    obtain ⟨r, tmp, fl, done⟩ := writes
    exact ⟨r, tmp, fl, by simp only [changeCode, done, transfer, if_true]⟩

theorem turnCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (x : State f) (ready : s.skip = 0) (frame : s.stack = f.locals.cells x ++ ra :: stack) :
    Aligned f s ra stack (turn f s.args s.r10 x) (machineTurn (compile f) s) := by
  have loc := (f.locals.layout x).attach (ra :: stack)
  rw [← frame] at loc
  have inv := predicatesWith f.invariants s ready _ _ _ loc
  simp only [Tested] at inv
  unfold machineTurn
  change Aligned _ _ _ _ _
    (transfer _ (run ((tests f.invariants f.locals.slots ++ lower f.test f.locals.slots) ++ _) _))
  rw [sequence, sequence]
  simp only [turn]
  split at inv
  · rename_i holds
    obtain ⟨r, tmp, fl, checked⟩ := inv
    let t := {s with rax := r, r11 := tmp, flags := fl, skip := 0}
    have guardOk := expressionWith f.test t rfl _ _ _ loc
    simp only [t] at guardOk
    simp only [holds, if_true, checked]
    cases ev : eval s.args s.r10 f.test (f.locals.view x) with
    | none =>
      simp only [ev, Computed] at guardOk
      simp only [guardOk, transfer, Aligned, observation]
    | some v =>
      simp only [ev, Computed] at guardOk
      obtain ⟨tmp', fl', done⟩ := guardOk
      let tested := {s with rax := v, r11 := tmp', flags := flagsAfter v v.toInt, skip := 0}
      have zero : (flagsAfter v v.toInt).zero = decide (v.toInt = 0) := rfl
      simp only [done, run, step, if_true, perform, zero]
      by_cases hz : v.toInt = 0
      · have skipped := skippingPast (changeCode f) tested 5
        have exits := exitCorrect f tested ra stack x rfl frame
        simp only [tested] at skipped exits
        simp only [if_pos hz, decide_eq_true hz, if_true, skipped, Aligned, transfer]
        simp only [show (5 : Nat) ≠ 0 by decide, show ¬ (5 : Nat) < 5 by decide, if_false,
          Nat.sub_self, exits]
      · simp only [if_neg hz, decide_eq_false hz, Bool.false_eq_true, if_false]
        exact changeCorrect f tested ra stack x rfl frame
  · rename_i failed
    simp only [if_neg failed, inv, transfer, Aligned, observation]

theorem observeCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (n : Nat) (high : Except (Option Word) (State f)) (low : Except Stop CPU)
    (rel : Aligned f s ra stack high low) :
    observe (machineTurn (compile f)) n low =
      (observe (turn f s.args s.r10) n high).map (fun v => observation v ra stack) := by
  induction n generalizing high low with
  | zero =>
    cases high with
    | error e => simp only [Aligned] at rel; simp [rel, observe]
    | ok x =>
      obtain ⟨_, _, _, eq⟩ := rel
      simp [eq, observe]
  | succ n ih =>
    cases high with
    | error e => simp only [Aligned] at rel; simp [rel, observe]
    | ok x =>
      obtain ⟨r, tmp, fl, eq⟩ := rel
      simp only [eq, observe]
      apply ih
      let t := {s with rax := r, r11 := tmp, flags := fl, stack := f.locals.cells x ++ ra :: stack, skip := 0}
      exact turnCorrect f t ra stack x rfl rfl

def Encoded (f : Function) (text : List Nat) : Prop :=
  decodeAt text (span (compile f).entry) (span (compile f).cycle) = some (compile f)

def runObject (f : Function) (text : List Nat) (s : CPU) (n : Nat) : Option Stop :=
  execute text (span (compile f).entry) (span (compile f).cycle) s n

def Code.bytes (code : Code) : Nat :=
  span code.entry + span code.cycle + 5 + span code.exit

theorem decodedBytes {text : List Nat} {entry cycle : Nat} {code : Code}
    (decoded : decodeAt text entry cycle = some code) :
    code.bytes = text.length := by
  simp only [decodeAt] at decoded
  split at decoded
  · rename_i a b c d tail boundary
    split at decoded <;> simp at decoded
    simp only [Option.bind_eq_some, Option.some.injEq] at decoded
    obtain ⟨_, start, _, round, _, finish, rfl⟩ := decoded
    have size := congrArg List.length boundary
    simp only [List.length_drop, List.length_cons] at size
    simp only [Code.bytes, decodedWidth start, decodedWidth round, decodedWidth finish,
      List.length_take, List.length_drop]
    omega
  · simp at decoded

-- Reachable headers include entry and every successful taken back edge.
inductive Reaches (code : Code) (initial : CPU) : CPU → Prop
  | entry {s} (first : run code.entry initial = .ok s) : Reaches code initial s
  | back {s t} (before : Reaches code initial s) (step : machineTurn code s = .ok t) :
      Reaches code initial t

def Header (f : Function) (initial t : CPU) (tail : List Word) : Prop :=
  t.args = initial.args ∧ t.r10 = initial.r10 ∧ t.skip = 0 ∧
  ∃ x : State f, t.stack = f.locals.cells x ++ tail

theorem Aligned.frame {f s ra stack high} {t : CPU}
    (rel : Aligned f s ra stack high (.ok t)) : Header f s t (ra :: stack) := by
  cases high with
  | error => simp [Aligned] at rel
  | ok x =>
    obtain ⟨_, _, _, eq⟩ := rel
    cases eq
    exact ⟨rfl, rfl, rfl, x, rfl⟩

theorem headerFrame {f : Function} {s : CPU} {ra : Word} {stack : List Word}
    (ready : s.skip = 0) (frame : s.stack = ra :: stack)
    {t : CPU} (reaches : Reaches (compile f) s t) : Header f s t (ra :: stack) := by
  induction reaches with
  | entry first =>
    have rel := entryCorrect f s ra stack ready frame
    rw [first] at rel
    exact rel.frame
  | @back t u _ step ih =>
    obtain ⟨args, saved, clear, x, words⟩ := ih
    have rel := turnCorrect f t ra stack x clear words
    rw [step] at rel
    obtain ⟨args', saved', frame'⟩ := rel.frame
    exact ⟨args'.trans args, saved'.trans saved, frame'⟩

def Within (limit : Nat) (code : List Inst) (s : CPU) : Prop :=
  ∀ front back t, code = front ++ back → run front s = .ok t → t.stack.length ≤ limit

theorem within {limit : Nat} {code : List Inst} {s : CPU}
    (fits : s.stack.length + pushes code ≤ limit) : Within limit code s := by
  intro front back t eq ok
  have := runPushes front s t ok
  rw [eq, pushesAppend] at fits
  omega

def Code.stackWords (code : Code) : Nat :=
  pushes code.entry + pushes code.cycle + pushes code.exit

def Function.stackWords (f : Function) : Nat := (compile f).stackWords

def Bounded (f : Function) (code : Code) (s : CPU) : Prop :=
  let limit := s.stack.length + code.stackWords
  Within limit code.entry s ∧
  ∀ t, Reaches code s t →
    Header f s t s.stack ∧ Within limit code.cycle t ∧
    ∀ u, run code.cycle t = .ok u → 5 ≤ u.skip →
      Within limit code.exit {u with skip := u.skip - 5}

theorem bounded (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack) : Bounded f (compile f) s := by
  have reserve : f.locals.count ≤ pushes (compile f).entry := by
    rw [compile, pushesAppend]
    exact Nat.le_trans f.locals.reserves (Nat.le_add_left _ _)
  simp only [Bounded, Code.stackWords]
  constructor
  · apply within
    omega
  · intro t reaches
    have header := headerFrame ready frame reaches
    rw [← frame] at header
    refine ⟨header, within ?_, ?_⟩
    · obtain ⟨_, _, _, x, words⟩ := header
      rw [words, List.length_append, Locals.cellCount]
      omega
    · intro u done _
      obtain ⟨_, _, _, x, words⟩ := header
      have room := runPushes _ _ _ done
      rw [words, List.length_append, Locals.cellCount] at room
      apply within
      simp only
      omega

def StackBound (f : Function) (text : List Nat) : Prop :=
  f.stackWords ≤ text.length ∧
  ∀ code, decodeAt text (span (compile f).entry) (span (compile f).cycle) = some code →
    ∀ (s : CPU) (ra : Word) (stack : List Word),
      Bounded f code {s with stack := ra :: stack, skip := 0}

theorem stackBound (f : Function) (text : List Nat) (decoding : Encoded f text) :
    StackBound f text := by
  unfold Encoded at decoding
  constructor
  · have entry := pushesSpan (compile f).entry
    have cycle := pushesSpan (compile f).cycle
    have exit := pushesSpan (compile f).exit
    rw [← decodedBytes decoding]
    unfold Function.stackWords Code.stackWords Code.bytes
    omega
  · intro code actual s ra stack
    have same : code = compile f := Option.some.inj (actual.symm.trans decoding)
    rw [same]
    exact bounded f _ ra stack rfl rfl

-- The ghost measure and the number of visits do not affect code size.
def Function.codeBound (f : Function) : Nat :=
  21 + 3 * f.locals.count + Locals.storeBound f.changes +
    28 * (conditionNodes f.pre + f.locals.initNodes + conditionNodes f.invariants +
      f.test.nodes + f.result.nodes + conditionNodes f.post)

theorem byteBound (f : Function) (text : List Nat) (decoding : Encoded f text) :
    text.length ≤ f.codeBound := by
  unfold Encoded at decoding
  rw [← decodedBytes decoding]
  have pre := spanTests f.pre
  have init := f.locals.loadBytes
  have inv := spanTests f.invariants f.locals.slots
  have test := spanExpression f.test f.locals.slots
  have change := f.locals.storeBytes f.changes
  have exit := spanExpression f.result f.locals.slots
  have release := Locals.releaseBytes f.locals.count
  have post := spanFinish f.post
  simp only [Code.bytes, Function.codeBound, compile, changeCode, spanAppend, span, Inst.width]
  omega

def Preserves (f : Function) (text : List Nat) : Prop :=
  Encoded f text ∧ StackBound f text ∧ text.length ≤ f.codeBound ∧
  ∀ (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word) (n : Nat),
    runObject f text {initial with args := a, stack := ra :: stack, skip := 0} n =
      (meaning f a initial.r10 n).map (fun v => observation v ra stack)

theorem translation (f : Function) (text : List Nat) (decoding : Encoded f text) :
    Preserves f text := by
  refine ⟨decoding, stackBound f text decoding, byteBound f text decoding, ?_⟩
  intro a initial ra stack n
  let s := {initial with args := a, stack := ra :: stack, skip := 0}
  unfold Encoded at decoding
  simp only [runObject, execute, decoding, meaning]
  exact observeCorrect f s ra stack n _ _ (entryCorrect f s ra stack rfl rfl)

theorem actualHeaderRegisters (f : Function) (text : List Nat)
    (proof : Preserves f text) (code : Code)
    (decoding : decodeAt text (span (compile f).entry) (span (compile f).cycle) = some code)
    (s t : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack)
    (reaches : Reaches code s t) : Header f s t (ra :: stack) := by
  have same : code = compile f := Option.some.inj (decoding.symm.trans proof.1)
  rw [same] at reaches
  exact headerFrame ready frame reaches

-- A ghost measure has to evaluate to a nonnegative signed word at
-- each loop header, including the last one.
def Visit (f : Function) (a : Inputs) (old : Word) (x : State f) (rank : Nat) : Prop :=
  let env := f.locals.view x
  conditions a old f.invariants env = some true ∧
  ∃ value, eval a old f.measure env = some value ∧ value.toInt = (rank : Int)

def Progress (f : Function) (a : Inputs) (old : Word) : Prop :=
  ∀ x rank, Visit f a old x rank →
    let env := f.locals.view x
    ∃ v, eval a old f.test env = some v ∧
      if v.toInt = 0 then
        ∃ value, eval a old f.result env = some value ∧ conditions a value f.post = some true
      else
        ∃ y smaller, f.locals.change a old f.changes x = some y ∧
          Visit f a old y smaller ∧ smaller < rank

def Meets (f : Function) : Prop :=
  (∃ a, conditions a 0 f.pre = some true) ∧
  ∀ a old,
    conditions a old f.pre ≠ none ∧
    (conditions a old f.pre = some true →
      (∀ v, conditions a v f.post ≠ none) ∧
      (∃ x rank, f.locals.initial a old = some x ∧ Visit f a old x rank) ∧
      Progress f a old)

theorem finishWithin {f : Function} {a : Inputs} {old : Word} (progress : Progress f a old)
    (x : State f) (rank n : Nat) (valid : Visit f a old x rank) (room : rank < n) :
    ∃ v, observe (turn f a old) n (.ok x) = some (some v) ∧ conditions a v f.post = some true := by
  induction n generalizing x rank with
  | zero => omega
  | succ n ih =>
    obtain ⟨v, test, action⟩ := progress x rank valid
    simp only [observe, turn, valid.1, if_true, test]
    split at action
    · rename_i done
      obtain ⟨value, result, post⟩ := action
      exact ⟨value, by simp [done, result, returned, post, observe], post⟩
    · rename_i again
      obtain ⟨y, smaller, change, established, decreases⟩ := action
      simp only [if_neg again, change, advance]
      exact ih y smaller established (by omega)

def Certified (f : Function) (text : List Nat) : Prop :=
  Preserves f text ∧ Meets f ∧
  ∀ (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word),
    conditions a initial.r10 f.pre = some true →
    ∃ n v, runObject f text {initial with args := a, stack := ra :: stack, skip := 0} n =
      some (.returned v ra stack) ∧ conditions a v f.post = some true

-- Expose the observation bound at the byte level together with the
-- initialization and rank facts needed to express it in terms of inputs.
theorem returnWithin {f : Function} {text : List Nat} (code : Preserves f text)
    (proof : Meets f) (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word)
    (entry : conditions a initial.r10 f.pre = some true) :
    ∃ x rank v, f.locals.initial a initial.r10 = some x ∧ Visit f a initial.r10 x rank ∧
      runObject f text {initial with args := a, stack := ra :: stack, skip := 0} (rank + 1) =
        some (.returned v ra stack) ∧ conditions a v f.post = some true := by
  obtain ⟨_, ⟨x, rank, init, valid⟩, progress⟩ := (proof.2 a initial.r10).2 entry
  obtain ⟨v, reached, post⟩ := finishWithin progress x rank (rank + 1) valid (Nat.lt_succ_self _)
  refine ⟨x, rank, v, init, valid, ?_, post⟩
  rw [code.2.2.2]
  simp only [meaning, start, entry, init, if_true, advance, reached]
  rfl

theorem link {f : Function} {text : List Nat} (code : Preserves f text)
    (proof : Meets f) : Certified f text := by
  refine ⟨code, proof, ?_⟩
  intro a initial ra stack entry
  obtain ⟨_, rank, v, _, _, returned⟩ := returnWithin code proof a initial ra stack entry
  exact ⟨rank + 1, v, returned⟩

-- Every reached machine header contains values satisfying the actual
-- source invariants, including a well-defined, nonnegative measure.
theorem actualHeaderVisit {f : Function} {text : List Nat} {code : Code}
    (proof : Certified f text)
    (decoded : decodeAt text (span (compile f).entry) (span (compile f).cycle) = some code)
    {s t : CPU} {ra : Word} {stack : List Word}
    (ready : s.skip = 0) (frame : s.stack = ra :: stack)
    (entry : conditions s.args s.r10 f.pre = some true) (reaches : Reaches code s t) :
    ∃ x rank, t.stack = f.locals.cells x ++ ra :: stack ∧ Visit f s.args s.r10 x rank := by
  have same : code = compile f := Option.some.inj (decoded.symm.trans proof.1.1)
  rw [same] at reaches
  obtain ⟨_, initial, progress⟩ := (proof.2.1.2 s.args s.r10).2 entry
  induction reaches with
  | entry first =>
    obtain ⟨x, rank, init, valid⟩ := initial
    have rel := entryCorrect f s ra stack ready frame
    simp only [first, start, entry, if_true, init, advance, Aligned] at rel
    obtain ⟨_, _, _, eq⟩ := rel
    cases eq
    exact ⟨x, rank, rfl, valid⟩
  | @back t u before step ih =>
    obtain ⟨args, old, clear, _⟩ := headerFrame ready frame before
    obtain ⟨x, rank, cells, valid⟩ := ih
    obtain ⟨v, test, action⟩ := progress x rank valid
    have rel := turnCorrect f t ra stack x clear cells
    simp only [step, args, old, turn, valid.1, if_true, test] at rel
    split at action
    · rename_i done
      simp [done, Aligned] at rel
    · rename_i again
      obtain ⟨y, smaller, changed, next, _⟩ := action
      simp only [if_neg again, changed, advance, Aligned] at rel
      obtain ⟨_, _, _, eq⟩ := rel
      cases eq
      exact ⟨y, smaller, rfl, next⟩

end Loop
