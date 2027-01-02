namespace Calls

-- One local leaf. Only the caller is an externally visible System V entry.
structure Function where
  pre : List Expr
  actuals : List Expr
  helper : Xeno.Function
  post : List Expr

-- A successful call can return immediately or bind the value before a block.
structure Binding where
  id : Nat
  body : Block
  width : Option Narrow

-- A leaf postcondition may constrain only the low bits of a returned word.
-- Reestablish the source integer representation before storing it in a slot.
@[simp] def Binding.input (b : Binding) : Expr :=
  match b.width with
  | none => .result
  | some k => .unary (.low k) .result

def Binding.receive (b : Binding) : List Inst :=
  match b.width with
  | none => []
  | some k => [.extend k]

abbrev Suffix := Option Binding

@[simp] def nextValue (k : Suffix) (a : Inputs) (v : Word) (env : Env := fun _ => none) :
    Option Word :=
  match k with
  | none => some v
  | some b => (executeBlock a v (.bind b.id b.input b.body) env).value

def nextCode (k : Suffix) (slots : Slots := fun _ => none) : List Inst :=
  match k with
  | none => []
  | some b =>
    .saveResult :: match slots b.id with
      | some _ => [.ud2]
      | none => b.receive ++
          (.push :: (lowerBlock b.body false (update (raised slots) b.id 0) ++ [.popRight]))

-- MOV R10,RAX makes the value independent of arbitrary helper scratch registers.
-- Binding .result would start by moving R10 back into RAX, which already holds it.
theorem nextCorrect (k : Suffix) (s : CPU) (ready : s.skip = 0) (env : Env) (slots : Slots)
    (cells tail : List Word) (frame : s.stack = cells ++ tail) (loc : Located env slots cells 0)
    (unique : Distinct slots) :
    Computed {s with r10 := if k.isSome then s.rax else s.r10, stack := tail}
      (nextValue k s.args s.rax env) (run (nextCode k slots ++ Stack.release cells.length) s) := by
  cases k with
  | none =>
    obtain ⟨tmp, done⟩ := Stack.releaseCorrect s cells tail ready frame
    exact ⟨tmp, s.flags, by simp only [nextCode, List.nil_append, done]; rw [← ready]; rfl⟩
  | some b =>
    have h := releaseAfterBlock (blocks (.bind b.id b.input b.body)
      {s with r10 := s.rax} ready false env slots cells tail frame loc unique)
    cases atId : slots b.id <;> cases k : b.width <;>
      simp only [nextValue, nextCode, Binding.input, Binding.receive, k, lowerBlock, lower,
        Unary.code, atId, List.cons_append, List.nil_append, run, step, ready, if_true,
        perform] at h ⊢ <;> exact h

def nextBytes : Suffix → Nat
  | none => 0
  | some b => 6 + span b.receive + 28 * b.body.nodes

theorem spanNext (k : Suffix) (slots : Slots) : span (nextCode k slots) ≤ nextBytes k := by
  cases k with
  | none => exact Nat.le_refl 0
  | some b =>
    have := spanBlock b.body false (update (raised slots) b.id 0)
    cases atId : slots b.id <;>
      simp only [nextCode, nextBytes, atId, spanAppend, span, Inst.width] <;> omega

def registers : List Arg := [.rdi, .rsi, .rdx, .rcx, .r8, .r9]

def write (a : Inputs) (r : Arg) (w : Word) : Inputs := fun q =>
  match r, q with
  | .rdi, .rdi | .rsi, .rsi | .rdx, .rdx | .rcx, .rcx | .r8, .r8 | .r9, .r9 => w
  | _, _ => a q

-- Pair each argument with its formal register in source order.
def assign (a : Inputs) : List Arg → List Word → Inputs
  | r :: rs, v :: vs => write (assign a rs vs) r v
  | _, _ => a

def evaluate (a : Inputs) (old : Word) (es : List Expr) (env : Env := fun _ => none) :
    Option (List Word) :=
  match es with
  | [] => some []
  | e :: es => do
    let v ← eval a old e env
    return v :: (← evaluate a old es env)

def frameArgs (f : Function) (a : Inputs) (old : Word) (p : Prefix) :
    Option (Env × List Word) :=
  if conditions a old f.pre = some true then do
    let env ← p.evaluate a old
    return (env, ← evaluate a old f.actuals env)
  else none

def arguments (f : Function) (a : Inputs) (old : Word) : Option (List Word) :=
  (frameArgs f a old []).map Prod.snd

def finalValue (f : Function) (k : Suffix) (a : Inputs) (v : Word)
    (env : Env := fun _ => none) : Option Word :=
  match nextValue k a v env with
  | none => none
  | some w => if conditions a w f.post = some true then some w else none

theorem finishNext (f : Function) (k : Suffix) (s : CPU) (ra : Word)
    (stack cells : List Word) (env : Env) (slots : Slots) (ready : s.skip = 0)
    (frame : s.stack = cells ++ (ra :: stack)) (loc : Located env slots cells 0)
    (unique : Distinct slots) :
    run ((nextCode k slots ++ Stack.release cells.length) ++ finish f.post) s =
      .error (observation (finalValue f k s.args s.rax env) ra stack) := by
  have e := nextCorrect k s ready env slots cells (ra :: stack) frame loc unique
  rw [sequence, finalValue]
  cases ev : nextValue k s.args s.rax env with
  | none =>
    simp only [Computed, ev] at e
    simp only [e, observation]
  | some w =>
    simp only [Computed, ev] at e
    obtain ⟨tmp, fl, done⟩ := e
    have exits := finish_correct f.post {s with
      rax := w, r10 := if k.isSome then s.rax else s.r10,
      r11 := tmp, flags := fl, skip := 0, stack := ra :: stack} ra stack rfl rfl
    simp only [done, exits]
    split <;> rfl

def meaning (f : Function) (a : Inputs) (old : Word) (k : Suffix := none)
    (p : Prefix := []) : Option Word :=
  match frameArgs f a old p with
  | none => none
  | some (env, vs) =>
    match Xeno.meaning f.helper (assign a registers vs) old with
    | none => none
    | some v => finalValue f k a v env

-- Actuals are evaluated with the original argument registers still live.
def prepare (es : List Expr) (slots : Slots := fun _ => none) : List Inst :=
  match es with
  | [] => []
  | e :: es => lower e slots ++ (.push :: prepare es (raised slots))

def Prepared (s : CPU) (values : Option (List Word)) (out : Except Stop CPU) : Prop :=
  match values with
  | none => out = .error .trap
  | some vs => ∃ x tmp fl, out = .ok {s with rax := x, r11 := tmp, flags := fl,
                                             stack := vs.reverse ++ s.stack, skip := 0}

theorem prepareCorrect (actuals : List Expr) (s : CPU) (ready : s.skip = 0)
    (env : Env) (slots : Slots) (frame : Nat) (layout : Located env slots s.stack frame) :
    Prepared s (evaluate s.args s.r10 actuals env) (run (prepare actuals slots) s) := by
  induction actuals generalizing s slots with
  | nil => exact ⟨s.rax, s.r11, s.flags, by simp [prepare, run, ready.symm]⟩
  | cons e es ih =>
    have first := expressionWith e s ready env slots frame layout
    rw [prepare, sequence]
    cases ev : eval s.args s.r10 e env with
    | none =>
      simp only [Computed, ev] at first
      simp [evaluate, ev, first, Prepared]
    | some v =>
      simp only [Computed, ev] at first
      obtain ⟨tmp, fl, done⟩ := first
      let next := {s with rax := v, r11 := tmp, flags := fl, stack := v :: s.stack, skip := 0}
      specialize ih next rfl _ (layout.push v)
      cases tail : evaluate s.args s.r10 es env with
      | none =>
        simp only [Prepared, next, tail] at ih
        simp [evaluate, ev, tail, Prepared, done, run, step, perform, ih]
      | some vs =>
        simp only [Prepared, next, tail] at ih
        obtain ⟨x, t, fl', rest⟩ := ih
        simp [evaluate, ev, tail, Prepared, done, run, step, perform, rest]

-- POP encodings are read in execution order, most recently pushed actual first.
def decodePops : List Nat → Option (List Arg)
  | [] => some []
  | 0x5f :: t => (decodePops t).map (.rdi :: ·)
  | 0x5e :: t => (decodePops t).map (.rsi :: ·)
  | 0x5a :: t => (decodePops t).map (.rdx :: ·)
  | 0x59 :: t => (decodePops t).map (.rcx :: ·)
  | 0x41 :: 0x58 :: t => (decodePops t).map (.r8 :: ·)
  | 0x41 :: 0x59 :: t => (decodePops t).map (.r9 :: ·)
  | _ => none

def pop : List Arg → CPU → Option CPU
  | [], s => some s
  | r :: rs, s =>
    match s.stack with
    | [] => none
    | v :: vs => pop rs {s with args := write s.args r v, stack := vs}

theorem popAppend (xs ys : List Arg) (s : CPU) :
    pop (xs ++ ys) s = (pop xs s).bind (pop ys) := by
  induction xs generalizing s with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.cons_append, pop]
    split
    · rfl
    · exact ih _

theorem pass (rs : List Arg) (vs : List Word) (s : CPU) (enough : vs.length ≤ rs.length) :
    pop (rs.take vs.length).reverse {s with stack := vs.reverse ++ s.stack} =
      some {s with args := assign s.args rs vs} := by
  induction vs generalizing rs s with
  | nil => cases rs <;> rfl
  | cons v vs ih =>
    cases rs with
    | nil => simp at enough
    | cons r rs =>
      simp only [List.length_cons, Nat.succ_le_succ_iff] at enough
      specialize ih rs {s with stack := v :: s.stack} enough
      simp only [List.length_cons, List.take_succ_cons, List.reverse_cons,
        List.append_assoc, List.cons_append, List.nil_append, popAppend, ih]
      rfl

theorem arity {a old es env vs} (ok : evaluate a old es env = some vs) :
    vs.length = es.length := by
  induction es generalizing vs with
  | nil => cases ok; rfl
  | cons e es ih =>
    cases h : eval a old e env <;> cases k : evaluate a old es env <;> simp [evaluate, h, k] at ok
    subst vs
    simp [ih k]

-- Save a pad word below the six original argument registers.
def save : List Inst :=
  [.push, .loadArg .rdi, .push, .loadArg .rsi, .push, .loadArg .rdx, .push,
   .loadArg .rcx, .push, .loadArg .r8, .push, .loadArg .r9, .push]

def saved (a : Inputs) (pad : Word) (tail : List Word) : List Word :=
  a .r9 :: a .r8 :: a .rcx :: a .rdx :: a .rsi :: a .rdi :: pad :: tail

theorem saveCorrect (s : CPU) :
    run save {s with skip := 0} =
      .ok {s with rax := s.args .r9, stack := saved s.args s.rax s.stack, skip := 0} := by
  rfl

theorem restoreCorrect (a : Inputs) (pad : Word) (s : CPU) :
    pop registers.reverse {s with stack := saved a pad s.stack} =
      some {s with args := a, stack := pad :: s.stack} := by
  have same : assign s.args registers [a .rdi, a .rsi, a .rdx, a .rcx, a .r8, a .r9] = a := by
    funext r
    cases r <;> rfl
  change some {s with args := assign s.args registers [a .rdi, a .rsi, a .rdx, a .rcx, a .r8, a .r9],
                      stack := pad :: s.stack} = _
  rw [same]

-- Six saved registers and one alignment word sit above the live prefix slots.
def shiftSlots (slots : Slots) : Nat → Slots
  | 0 => slots
  | n+1 => raised (shiftSlots slots n)

theorem shiftLayout {env slots stack frame} (loc : Located env slots stack frame)
    (values : List Word) :
    Located env (shiftSlots slots values.length) (values ++ stack) frame := by
  induction values with
  | nil => exact loc
  | cons x _ ih => exact ih.push x

def savedSlots (slots : Slots) := shiftSlots slots (registers.length + 1)

theorem savedLayout {env slots cells} (loc : Located env slots cells 0)
    (a : Inputs) (pad : Word) (tail : List Word) :
    Located env (savedSlots slots) (saved a pad (cells ++ tail)) tail.length :=
  shiftLayout (loc.attach tail) (saved a pad [])

def Function.before (f : Function) (p : Prefix := []) :=
  tests f.pre ++ (p.enter ++ (save ++ prepare f.actuals (savedSlots p.slots)))
def Function.passRegs (f : Function) := (registers.take f.actuals.length).reverse
def Function.after (f : Function) (k : Suffix := none) (p : Prefix := []) :=
  .popRight :: ((nextCode k p.slots ++ Stack.release p.depth) ++ finish f.post)

def popWidth : List Arg → Nat
  | [] => 0
  | .r8 :: rs | .r9 :: rs => 2 + popWidth rs
  | _ :: rs => 1 + popWidth rs

-- Boundaries are hints. Each segment must decode completely, with a forward
-- CALL whose little-endian rel32 lands on the first byte of the helper.
structure Layout where
  entryBytes : Nat
  passBytes : Nat
  exitBytes : Nat

def Layout.resume (l : Layout) := l.entryBytes + l.passBytes + 5
def Layout.delta (l : Layout) := 8 + l.exitBytes
def Layout.target (l : Layout) := l.resume + l.delta

def Function.layout (f : Function) (k : Suffix := none) (p : Prefix := []) : Layout :=
  ⟨span (f.before p), popWidth f.passRegs, span (f.after k p)⟩

def decodeCall : List Nat → Option Nat
  | 0xe8 :: a :: b :: c :: d :: _ =>
    if a < 256 ∧ b < 256 ∧ c < 256 ∧ d < 128 then some (displacement a b c d) else none
  | _ => none

structure Image where
  size : Nat
  entry : Option (List Inst)
  args : Option (List Arg)
  offset : Option Nat
  restore : Option (List Arg)
  exit : Option (List Inst)
  helper : Option (List Inst)

def read (l : Layout) (text : List Nat) : Image :=
  ⟨text.length,
   decode (text.take l.entryBytes),
   decodePops ((text.drop l.entryBytes).take l.passBytes),
   decodeCall (text.drop (l.entryBytes + l.passBytes)),
   decodePops ((text.drop l.resume).take 8),
   decode ((text.drop (l.resume + 8)).take l.exitBytes),
   decode (text.drop l.target)⟩

def expected (f : Function) (k : Suffix := none) (p : Prefix := []) : Image :=
  ⟨(f.layout k p).target + span (compile f.helper),
   some (f.before p), some f.passRegs, some (f.layout k p).delta,
   some registers.reverse, some (f.after k p), some (compile f.helper)⟩

def Valid (f : Function) (text : List Nat) (k : Suffix := none) (p : Prefix := []) : Prop :=
  (decide (f.actuals.length ≤ 6), read (f.layout k p) text) = (true, expected f k p)

-- The scalar RET reports RAX, the popped PC and the remaining stack. Treat
-- every other caller-saved register and all flags as arbitrary on resumption.
def resume (regs : List Arg) (code : List Inst) (pc : Word) (clobber : CPU) : Stop → Stop
  | .invalid => .invalid
  | .trap => .trap
  | .returned v address frame =>
    if address = pc then
      match pop regs {clobber with rax := v, stack := frame, skip := 0} with
      | none => .invalid
      | some t =>
        match run code t with
        | .ok _ => .invalid
        | .error reason => reason
    else .invalid

def dispatch (code : List Inst) (args : List Arg) (s : CPU) : Except Stop CPU :=
  match run code s with
  | .error reason => .error reason
  | .ok t =>
    if t.skip = 0 then
      match pop args t with
      | none => .error .invalid
      | some u => .ok u
    else .error .invalid

def execute (l : Layout) (text : List Nat) (base : Word) (s clobber : CPU) : Stop :=
  let image := read l text
  match image.entry, image.args, image.offset, image.restore, image.exit with
  | some first, some args, some offset, some restore, some last =>
    match dispatch first args s with
    | .error reason => reason
    | .ok t =>
      let pc := base + BitVec.ofNat 64 l.resume
      let callee := {t with stack := pc :: t.stack}
      resume restore last pc clobber (Xeno.execute (text.drop (l.resume + offset)) callee)
  | _, _, _, _, _ => .invalid

def Dispatched (s : CPU) (p : Prefix) (values : Option (Env × List Word))
    (out : Except Stop CPU) : Prop :=
  match values with
  | none => out = .error .trap
  | some (env, vs) => ∃ cells : List Word, ∃ pad x tmp fl, cells.length = p.depth ∧
    Located env p.slots cells 0 ∧ Distinct p.slots ∧ out = .ok {s with
      args := assign s.args registers vs, rax := x, r11 := tmp, flags := fl,
      stack := saved s.args pad (cells ++ s.stack), skip := 0}

theorem dispatchCorrect (f : Function) (p : Prefix) (s : CPU) (ready : s.skip = 0)
    (fits : f.actuals.length ≤ 6) :
    Dispatched s p (frameArgs f s.args s.r10 p) (dispatch (f.before p) f.passRegs s) := by
  have checks := predicates f.pre s ready
  simp only [Tested] at checks
  simp only [dispatch, Function.before, sequence, frameArgs]
  split at checks
  · rename_i passed
    obtain ⟨x, r, flags, start⟩ := checks
    have entry := p.entry {s with rax := x, r11 := r, flags := flags, skip := 0} rfl
    simp only [start, passed, if_true]
    cases opened : p.evaluate s.args s.r10 with
    | none =>
      simp only [Opened, opened] at entry
      simp only [entry, Option.bind_eq_bind, Option.bind, Dispatched]
    | some env =>
      simp only [Opened, opened] at entry
      obtain ⟨cells, pad, tmp, fl, len, loc, unique, go⟩ := entry
      have saveOk := saveCorrect {s with rax := pad, r11 := tmp, flags := fl,
                                         stack := cells ++ s.stack}
      let next := {s with rax := s.args .r9, r11 := tmp, flags := fl,
                          stack := saved s.args pad (cells ++ s.stack), skip := 0}
      have prep := prepareCorrect f.actuals next rfl env _ _ (savedLayout loc s.args pad s.stack)
      simp only [go, saveOk, Option.bind_eq_bind, Option.bind]
      cases ev : evaluate s.args s.r10 f.actuals env with
      | none =>
        simp only [Prepared, next, ev] at prep
        simp only [Dispatched, prep]
      | some vs =>
        simp only [Prepared, next, ev] at prep
        obtain ⟨y, t, flags', done⟩ := prep
        have size := arity ev
        have room : vs.length ≤ registers.length := by rw [size]; exact fits
        have ok := pass registers vs {next with rax := y, r11 := t, flags := flags'} room
        rw [size] at ok
        simp only [next] at ok
        refine ⟨cells, pad, y, t, flags', len, loc, unique, ?_⟩
        simp only [done, if_true, Function.passRegs, ok]
  · rename_i failed
    simp [failed, checks, Dispatched]

theorem resumeCorrect (f : Function) (k : Suffix) (p : Prefix) (a : Inputs)
    (v pad pc ra : Word) (stack : List Word) (clobber : CPU)
    (env : Env) (cells : List Word) (len : cells.length = p.depth)
    (loc : Located env p.slots cells 0) (unique : Distinct p.slots) :
    resume registers.reverse (f.after k p) pc clobber
      (.returned v pc (saved a pad (cells ++ (ra :: stack)))) =
        observation (finalValue f k a v env) ra stack := by
  have restored := restoreCorrect a pad {clobber with
    rax := v, stack := cells ++ (ra :: stack), skip := 0}
  have exited := finishNext f k {clobber with
    args := a, rax := v, r11 := pad, stack := cells ++ (ra :: stack), skip := 0}
    ra stack cells env p.slots rfl rfl loc unique
  rw [len] at exited
  simp only [resume, if_true, restored, Function.after, run, step, perform, exited]

theorem execution (f : Function) (k : Suffix) (p : Prefix) (text : List Nat)
    (bytes : read (f.layout k p) text = expected f k p) (fits : f.actuals.length ≤ 6)
    (leaf : Xeno.Preserves f.helper (text.drop (f.layout k p).target))
    (base : Word) (a : Inputs) (initial clobber : CPU) (ra : Word) (stack : List Word) :
    execute (f.layout k p) text base {initial with args := a, stack := ra :: stack, skip := 0}
      clobber = observation (meaning f a initial.r10 k p) ra stack := by
  let s := {initial with args := a, stack := ra :: stack, skip := 0}
  have dispatched := dispatchCorrect f p s rfl fits
  simp only [s, Dispatched] at dispatched
  simp only [execute, bytes, expected, meaning]
  cases args : frameArgs f a initial.r10 p with
  | none =>
    simp only [args] at dispatched
    simp only [dispatched, observation]
  | some values =>
    obtain ⟨env, vs⟩ := values
    simp only [args] at dispatched
    obtain ⟨cells, pad, x, tmp, fl, len, loc, unique, done⟩ := dispatched
    let next := {initial with rax := x, r11 := tmp, flags := fl}
    let pc := base + BitVec.ofNat 64 (f.layout k p).resume
    have result := leaf.2.2 (assign a registers vs) next pc (saved a pad (cells ++ (ra :: stack)))
    simp only [Layout.target, next, pc] at result
    simp only [done, Layout.target, result]
    cases ev : Xeno.meaning f.helper (assign a registers vs) initial.r10 with
    | none => rfl
    | some v =>
      exact resumeCorrect f k p a v pad pc ra stack clobber env cells len loc unique

def Function.codeBound (f : Function) (k : Suffix := none) (p : Prefix := []) :=
  55 + 28 * (conditionNodes f.pre + conditionNodes f.actuals + conditionNodes f.post)
     + f.helper.codeBound + nextBytes k + p.bytes + p.locals % 2 + 2 * p.depth

theorem spanPrepare (es : List Expr) (slots : Slots) :
    span (prepare es slots) ≤ 28 * conditionNodes es := by
  induction es generalizing slots with
  | nil => exact Nat.le_refl 0
  | cons e es ih =>
    have := spanExpression e slots
    specialize ih (raised slots)
    rw [prepare, spanAppend, span, Inst.width, conditionNodes]
    omega

theorem byteBound (f : Function) (k : Suffix) (p : Prefix) (text : List Nat)
    (size : text.length = (expected f k p).size)
    (helper : span (compile f.helper) ≤ f.helper.codeBound) : text.length ≤ f.codeBound k p := by
  have pre := spanTests f.pre (fun _ => none)
  have start := p.spanEnter
  have args := spanPrepare f.actuals (savedSlots p.slots)
  have post := spanFinish f.post
  have suffix := spanNext k p.slots
  have popped := Stack.releaseBytes p.depth
  have savedBytes : span save = 25 := rfl
  have passed : popWidth f.passRegs ≤ 8 := by
    unfold Function.passRegs registers
    generalize f.actuals.length = n
    match n with
    | 0 | 1 | 2 | 3 | 4 | 5 => decide
    | _ + 6 => rw [List.take_of_length_le (by simp)]; decide
  rw [size]
  simp only [expected, Layout.target, Layout.resume, Layout.delta, Function.layout,
    Function.before, Function.after, Function.codeBound, spanAppend, savedBytes, span, Inst.width]
  omega

-- Prefix bounds count every push in the segment, even on an untaken branch.
def Function.stackWords (f : Function) (k : Suffix := none) (p : Prefix := []) :=
  max (pushes (f.before p)) (p.depth + max (8 + f.helper.stackWords) (1 + pushes (f.after k p)))

def Within (start bound : Nat) (code : List Inst) : Prop :=
  ∀ (first rest : List Inst) (s t : CPU), code = first ++ rest → s.stack.length = start →
    run first s = .ok t → t.stack.length ≤ bound

theorem within {start bound : Nat} {code : List Inst} (room : start + pushes code ≤ bound) :
    Within start bound code := by
  intro first rest s t eq depth ok
  rw [eq, pushesAppend] at room
  have := runPushes first s t ok
  omega

theorem popDepth (regs : List Arg) (s t : CPU) (ok : pop regs s = some t) :
    t.stack.length + regs.length = s.stack.length := by
  induction regs generalizing s with
  | nil => cases ok; rfl
  | cons r rs ih =>
    cases frame : s.stack with
    | nil => simp [pop, frame] at ok
    | cons v vs =>
      simp only [pop, frame] at ok
      have tail := ih _ ok
      simp only [List.length_cons] at tail ⊢
      omega

def Aligned (depth : Nat) : Prop :=
  ∀ rsp : Nat, 8 * (depth + 1) ≤ rsp → rsp % 16 = 8 →
    (rsp - 8 * depth) % 16 = 0 ∧ (rsp - 8 * (depth + 1)) % 16 = 8

def StackBound (f : Function) (text : List Nat) (k : Suffix := none) (p : Prefix := []) : Prop :=
  (f.stackWords k p) ≤ text.length ∧
  (∀ regs s t, pop regs s = some t → t.stack.length + regs.length = s.stack.length) ∧
  ∀ s : CPU, s.skip = 0 →
    let high := s.stack.length + (f.stackWords k p)
    Within s.stack.length high (f.before p) ∧
    ∀ t, dispatch (f.before p) f.passRegs s = .ok t →
      t.stack.length = s.stack.length + p.depth + 7 ∧ Aligned (t.stack.length - s.stack.length) ∧
      Within (t.stack.length + 1) high (compile f.helper) ∧
      ∀ pc v address frame,
        Xeno.execute (text.drop (f.layout k p).target) {t with stack := pc :: t.stack} =
          .returned v address frame →
        address = pc ∧ frame = t.stack ∧
        ∀ clobber u : CPU, pop registers.reverse {clobber with rax := v, stack := frame, skip := 0}
          = some u → Within u.stack.length high (f.after k p)

theorem stackBound (f : Function) (k : Suffix) (p : Prefix) (text : List Nat)
    (size : text.length = (expected f k p).size)
    (fits : f.actuals.length ≤ 6) (leaf : Xeno.Preserves f.helper (text.drop (f.layout k p).target)) :
    StackBound f text k p := by
  refine ⟨?_, popDepth, ?_⟩
  · have entry := pushesSpan (f.before p)
    have frame : p.depth ≤ span (f.before p) := by
      simp only [Function.before, spanAppend]
      have := p.depthSpan
      omega
    have callee := pushesSpan (compile f.helper)
    have exit := pushesSpan (f.after k p)
    rw [size]
    simp only [expected, Layout.target, Layout.resume, Layout.delta, Function.layout,
      Function.stackWords, Xeno.Function.stackWords]
    omega
  intro s ready
  refine ⟨within (by unfold Function.stackWords; omega), ?_⟩
  intro t dispatchOk
  have h := dispatchCorrect f p s ready fits
  simp only [Dispatched, dispatchOk] at h
  split at h
  · contradiction
  rename_i vs _
  obtain ⟨cells, pad, x, tmp, fl, len, _, _, same⟩ := h
  cases same
  refine ⟨by simp [saved, len]; omega, ?_, within ?_, ?_⟩
  · intro rsp room align
    simp [saved, len, Prefix.depth] at room ⊢
    omega
  · simp only [saved, List.length_cons, List.length_append, Function.stackWords, Xeno.Function.stackWords]
    omega
  · intro pc v address frame ret
    have ran := leaf.2.2 (assign s.args registers vs) {s with rax := x, r11 := tmp, flags := fl}
      pc (saved s.args pad (cells ++ s.stack))
    rw [ran] at ret
    unfold observation at ret
    split at ret
    · contradiction
    cases ret
    refine ⟨rfl, rfl, ?_⟩
    intro clobber u ok
    have depth := popDepth _ _ _ ok
    apply within
    simp only [registers, List.length_reverse, saved, List.length_cons,
      List.length_nil, List.length_append, Function.stackWords] at depth ⊢
    omega

def Preserves (f : Function) (text : List Nat) (k : Suffix := none) (p : Prefix := []) : Prop :=
  Valid f text k p ∧ text.length ≤ f.codeBound k p ∧ StackBound f text k p ∧
  ∀ (base : Word) (a : Inputs) (initial clobber : CPU) (ra : Word) (stack : List Word),
    execute (f.layout k p) text base {initial with args := a, stack := ra :: stack, skip := 0}
      clobber = observation (meaning f a initial.r10 k p) ra stack

theorem translationFrom (p : Prefix) (k : Suffix) (f : Function) (text : List Nat)
    (valid : Valid f text k p) :
    Preserves f text k p := by
  obtain ⟨count, bytes⟩ := Prod.mk.inj valid
  have fits := of_decide_eq_true count
  have size : text.length = (expected f k p).size := congrArg Image.size bytes
  have decoded : decode (text.drop (f.layout k p).target) = some (compile f.helper) :=
    congrArg Image.helper bytes
  have leaf := Xeno.translation _ _ decoded
  have bound : span (compile f.helper) ≤ f.helper.codeBound := by
    rw [decodedWidth decoded]
    exact leaf.1
  exact ⟨valid, byteBound _ _ _ _ size bound, stackBound _ _ _ _ size fits leaf,
    execution _ _ _ _ bytes fits leaf⟩

theorem translationWith (k : Suffix) (f : Function) (text : List Nat) (valid : Valid f text k) :
    Preserves f text k :=
  translationFrom [] k f text valid

theorem translation (f : Function) (text : List Nat) (valid : Valid f text) :
    Preserves f text :=
  translationWith none f text valid

-- Require the whole leaf contract, including off-path precondition safety.
-- At the call site clients reason solely from the leaf's promised postcondition.
def Meets (f : Function) (k : Suffix := none) (p : Prefix := []) : Prop :=
  Xeno.Meets f.helper ∧
  (∃ a, conditions a 0 f.pre = some true) ∧
  ∀ a old, conditions a old f.pre ≠ none ∧
    (conditions a old f.pre = some true →
      (∀ v, conditions a v f.post ≠ none) ∧
      match p.evaluate a old with
      | none => False
      | some env =>
        ∃ vs, evaluate a old f.actuals env = some vs ∧
          conditions (assign a registers vs) old f.helper.pre = some true ∧
          ∀ v, conditions (assign a registers vs) v f.helper.post = some true →
            match k with
            | none => conditions a v f.post = some true
            | some b => ∃ w, nextValue (some b) a v env = some w ∧ conditions a w f.post = some true)

def Certified (f : Function) (text : List Nat) (k : Suffix := none) (p : Prefix := []) : Prop :=
  Preserves f text k p ∧ Meets f k p ∧
  ∀ (base : Word) (a : Inputs) (initial clobber : CPU) (ra : Word) (stack : List Word),
    conditions a initial.r10 f.pre = some true →
    ∃ v, execute (f.layout k p) text base {initial with args := a, stack := ra :: stack, skip := 0}
           clobber = .returned v ra stack ∧ conditions a v f.post = some true

theorem link {p : Prefix} {k : Suffix} {f : Function} {text : List Nat}
    (code : Preserves f text k p)
    (proof : Meets f k p) : Certified f text k p := by
  refine ⟨code, proof, ?_⟩
  intro base a initial clobber ra stack entry
  have site := ((proof.2.2 a initial.r10).2 entry).2
  cases opened : p.evaluate a initial.r10 with
  | none => simp only [opened] at site
  | some env =>
    simp only [opened] at site
    obtain ⟨vs, evaluated, pre, compose⟩ := site
    obtain ⟨v, body, post⟩ := ((proof.1.2 (assign a registers vs) initial.r10).2 pre).2
    have ok : ∃ w, nextValue k a v env = some w ∧ conditions a w f.post = some true := by
      have claim := compose v post
      cases k with
      | none => exact ⟨v, rfl, claim⟩
      | some => exact claim
    obtain ⟨w, result, claimed⟩ := ok
    refine ⟨w, ?_, claimed⟩
    rw [code.2.2.2]
    simp only [meaning, frameArgs, Xeno.meaning, entry, opened, evaluated, Option.bind_eq_bind,
      Option.bind, pure, pre, body, post, finalValue, result, claimed, if_true, observation]

end Calls
