-- Included after Compiler.lean in certificates containing one backward edge.
namespace Loop

structure Function where
  pre : List Expr
  slot : Nat
  init : Expr
  invariants : List Expr
  measure : Expr
  test : Expr
  change : Expr
  result : Expr
  post : List Expr

def single (id : Nat) (x : α) : Bindings α := update (fun _ => none) id x

def advance : Option Word → Except (Option Word) Word
  | some x => .ok x
  | none => .error none

def start (f : Function) (a : Inputs) (old : Word) : Except (Option Word) Word :=
  if conditions a old f.pre = some true then
    advance (eval a old f.init)
  else .error none

def returned (f : Function) (a : Inputs) : Option Word → Option Word
  | none => none
  | some v => if conditions a v f.post = some true then some v else none

def turn (f : Function) (a : Inputs) (old x : Word) : Except (Option Word) Word :=
  let env := single f.slot x
  if conditions a old f.invariants env = some true then
    match eval a old f.test env with
    | none => .error none
    | some v =>
      if v.toInt = 0 then .error (returned f a (eval a old f.result env))
      else advance (eval a old f.change env)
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

def slots (f : Function) := single f.slot (0 : Nat)

def changeCode (f : Function) : List Inst :=
  lower f.change (slots f) ++ [.writeStack 0]

def compile (f : Function) : Code where
  entry := tests f.pre ++ lower f.init ++ [.push]
  cycle := tests f.invariants (slots f) ++ lower f.test (slots f) ++
    (.test :: .jz (span (changeCode f) + 5) :: changeCode f)
  exit := lower f.result (slots f) ++ (.popRight :: finish f.post)

-- A successful back edge keeps exactly the carried word, the original
-- return address and the caller's suffix. Temporary registers may change.
def Aligned (s : CPU) (ra : Word) (stack : List Word) :
    Except (Option Word) Word → Except Stop CPU → Prop
  | .error e, out => out = .error (observation e ra stack)
  | .ok x, out => ∃ r tmp fl, out = .ok {s with
      rax := r, r11 := tmp, flags := fl, skip := 0, stack := x :: ra :: stack}

theorem entryCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack) :
    Aligned s ra stack (start f s.args s.r10) (run (compile f).entry s) := by
  have checks := predicates f.pre s ready
  simp only [Tested] at checks
  simp only [compile, start, sequence]
  split at checks
  · rename_i passed
    obtain ⟨x, tmp, fl, done⟩ := checks
    let t := {s with rax := x, r11 := tmp, flags := fl, skip := 0}
    have init := expression f.init t rfl
    simp only [t] at init
    simp only [passed, if_true, done]
    cases ev : eval s.args s.r10 f.init with
    | none =>
      simp only [ev, Computed] at init
      simp only [Aligned, advance, init, observation]
    | some v =>
      simp only [ev, Computed] at init
      obtain ⟨tmp', fl', loaded⟩ := init
      exact ⟨v, tmp', fl', by simp only [loaded, run, step, if_true, perform]; rw [frame]⟩
  · rename_i failed
    simp [failed, checks, Aligned, observation]

theorem carried (f : Function) (x : Word) :
    Located (single f.slot x) (slots f) [x] 0 := by
  refine ⟨by simp, ?_⟩
  intro id
  by_cases h : id = f.slot <;> simp [slots, single, update, h]

theorem exitCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (x : Word) (ready : s.skip = 0) (frame : s.stack = x :: ra :: stack) :
    run (compile f).exit s = .error (observation
      (returned f s.args (eval s.args s.r10 f.result (single f.slot x))) ra stack) := by
  have e := executeRhs (tail := ra :: stack) ready frame (carried f x) f.result
  simp only [compile, sequence]
  cases ev : eval s.args s.r10 f.result (single f.slot x) with
  | none =>
    simp only [ev, Computed] at e
    simp only [e, returned, observation]
  | some v =>
    simp only [ev, Computed] at e
    obtain ⟨tmp, fl, done⟩ := e
    let t := {s with rax := v, r11 := x, flags := fl, stack := ra :: stack, skip := 0}
    have checks := finish_correct f.post t ra stack rfl rfl
    simp only [t] at checks
    simp only [done, run, step, if_true, perform]
    rw [frame]
    simp only [checks, returned]
    split <;> rfl

theorem changeCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (x : Word) (ready : s.skip = 0) (frame : s.stack = x :: ra :: stack) :
    Aligned s ra stack (advance (eval s.args s.r10 f.change (single f.slot x)))
      (transfer (compile f) (run (changeCode f) s)) := by
  have e := executeRhs (tail := ra :: stack) ready frame (carried f x) f.change
  rw [changeCode, sequence]
  cases ev : eval s.args s.r10 f.change (single f.slot x) with
  | none =>
    simp only [ev, Computed] at e
    simp only [advance, e, transfer, Aligned, observation]
  | some v =>
    simp only [ev, Computed] at e
    obtain ⟨tmp, fl, done⟩ := e
    refine ⟨v, tmp, fl, ?_⟩
    simp only [done]
    simp [run, step, perform, transfer, frame]

theorem turnCorrect (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (x : Word) (ready : s.skip = 0) (frame : s.stack = x :: ra :: stack) :
    Aligned s ra stack (turn f s.args s.r10 x) (machineTurn (compile f) s) := by
  have loc := (carried f x).attach (ra :: stack)
  change Located _ _ (x :: ra :: stack) _ at loc
  rw [← frame] at loc
  have inv := predicatesWith f.invariants s ready _ _ _ loc
  simp only [Tested] at inv
  unfold machineTurn
  change Aligned _ _ _ _
    (transfer _ (run ((tests f.invariants (slots f) ++ lower f.test (slots f)) ++ _) _))
  rw [sequence, sequence]
  simp only [turn]
  split at inv
  · rename_i holds
    obtain ⟨r, tmp, fl, checked⟩ := inv
    let t := {s with rax := r, r11 := tmp, flags := fl, skip := 0}
    have guardOk := expressionWith f.test t rfl _ _ _ loc
    simp only [t] at guardOk
    simp only [holds, if_true, checked]
    cases ev : eval s.args s.r10 f.test (single f.slot x) with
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
    (n : Nat) (high : Except (Option Word) Word) (low : Except Stop CPU)
    (rel : Aligned s ra stack high low) :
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
      let t := {s with rax := r, r11 := tmp, flags := fl, stack := x :: ra :: stack, skip := 0}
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

theorem Aligned.frame {s ra stack high} {t : CPU}
    (rel : Aligned s ra stack high (.ok t)) :
    t.skip = 0 ∧ ∃ x, t.stack = x :: ra :: stack := by
  cases high with
  | error => simp [Aligned] at rel
  | ok x =>
    obtain ⟨_, _, _, eq⟩ := rel
    cases eq
    exact ⟨rfl, x, rfl⟩

theorem headerFrame {f : Function} {s : CPU} {ra : Word} {stack : List Word}
    (ready : s.skip = 0) (frame : s.stack = ra :: stack)
    {t : CPU} (reaches : Reaches (compile f) s t) :
    t.skip = 0 ∧ ∃ x, t.stack = x :: ra :: stack := by
  induction reaches with
  | entry first =>
    have rel := entryCorrect f s ra stack ready frame
    rw [first] at rel
    exact rel.frame
  | @back t u _ step ih =>
    obtain ⟨clear, x, words⟩ := ih
    have rel := turnCorrect f t ra stack x clear words
    rw [step] at rel
    exact rel.frame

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

def Bounded (code : Code) (s : CPU) : Prop :=
  let limit := s.stack.length + code.stackWords
  Within limit code.entry s ∧
  ∀ t, Reaches code s t →
    (∃ x, t.stack = x :: s.stack) ∧ Within limit code.cycle t ∧
    ∀ u, run code.cycle t = .ok u → 5 ≤ u.skip →
      Within limit code.exit {u with skip := u.skip - 5}

theorem bounded (f : Function) (s : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack) : Bounded (compile f) s := by
  have reserve : 1 ≤ pushes (compile f).entry := by
    simp only [compile, pushesAppend, pushes, Inst.pushed]
    omega
  simp only [Bounded, Code.stackWords]
  constructor
  · apply within
    omega
  · intro t reaches
    obtain ⟨_, x, words⟩ := headerFrame ready frame reaches
    rw [← frame] at words
    refine ⟨⟨x, words⟩, within ?_, ?_⟩
    · rw [words, List.length_cons]
      omega
    · intro u done _
      have room := runPushes _ _ _ done
      rw [words, List.length_cons] at room
      apply within
      simp only
      omega

def StackBound (f : Function) (text : List Nat) : Prop :=
  f.stackWords ≤ text.length ∧
  ∀ code, decodeAt text (span (compile f).entry) (span (compile f).cycle) = some code →
    ∀ (s : CPU) (ra : Word) (stack : List Word),
      Bounded code {s with stack := ra :: stack, skip := 0}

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

-- The proof-only measure and the number of visits do not affect code size.
def Function.codeBound (f : Function) : Nat :=
  32 + 28 * (conditionNodes f.pre + f.init.nodes + conditionNodes f.invariants +
    f.test.nodes + f.change.nodes + f.result.nodes + conditionNodes f.post)

theorem byteBound (f : Function) (text : List Nat) (decoding : Encoded f text) :
    text.length ≤ f.codeBound := by
  unfold Encoded at decoding
  rw [← decodedBytes decoding]
  have pre := spanTests f.pre
  have init := spanExpression f.init (fun _ => none)
  have inv := spanTests f.invariants (slots f)
  have test := spanExpression f.test (slots f)
  have change := spanExpression f.change (slots f)
  have exit := spanExpression f.result (slots f)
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

-- A ghost measure has to evaluate to a nonnegative signed word at
-- each loop header, including the last one.
def Visit (f : Function) (a : Inputs) (old x : Word) (rank : Nat) : Prop :=
  let env := single f.slot x
  conditions a old f.invariants env = some true ∧
  ∃ value, eval a old f.measure env = some value ∧ value.toInt = (rank : Int)

def Progress (f : Function) (a : Inputs) (old : Word) : Prop :=
  ∀ x rank, Visit f a old x rank →
    let env := single f.slot x
    ∃ v, eval a old f.test env = some v ∧
      if v.toInt = 0 then
        ∃ value, eval a old f.result env = some value ∧ conditions a value f.post = some true
      else
        ∃ y smaller, eval a old f.change env = some y ∧
          Visit f a old y smaller ∧ smaller < rank

def Meets (f : Function) : Prop :=
  (∃ a, conditions a 0 f.pre = some true) ∧
  ∀ a old,
    conditions a old f.pre ≠ none ∧
    (conditions a old f.pre = some true →
      (∀ v, conditions a v f.post ≠ none) ∧
      (∃ x rank, eval a old f.init = some x ∧ Visit f a old x rank) ∧
      Progress f a old)

theorem finishWithin {f : Function} {a : Inputs} {old : Word} (progress : Progress f a old)
    (x : Word) (rank n : Nat) (valid : Visit f a old x rank) (room : rank < n) :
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

theorem link {f : Function} {text : List Nat} (code : Preserves f text)
    (proof : Meets f) : Certified f text := by
  refine ⟨code, proof, ?_⟩
  intro a initial ra stack entry
  obtain ⟨_, ⟨x, rank, init, valid⟩, progress⟩ := (proof.2 a initial.r10).2 entry
  obtain ⟨v, reached, post⟩ := finishWithin progress x rank (rank + 1) valid (Nat.lt_succ_self _)
  refine ⟨rank + 1, v, ?_, post⟩
  rw [code.2.2.2]
  simp only [meaning, start, entry, init, if_true, advance, reached]
  rfl

end Loop
