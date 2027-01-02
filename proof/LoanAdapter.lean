
namespace Borrow.Adapter
open Xeno hiding Op finish
open Xeno.ABI

def forward : Body := ⟨[.pushBP, .setBP, .pushZero, .load false 32, .push,
  .load false 24, .push, .load false 16, .push], [.discard, .save 8, .jump, .read 8, .leave]⟩

structure Image where
  entry : Nat
  bridge : Nat
  policy : Nat
  first : List Nat
  second : List Nat
  third : List Nat

structure Loaded (i : Image) : Prop where
  first : destination i.entry forward i.first = some i.bridge
  second : destination i.bridge adapter i.second = some i.policy
  third : i.third = Xeno.text
  placed : i.entry + i.first.length ≤ i.bridge ∧ i.bridge + i.second.length ≤ i.policy ∧
    i.policy + i.third.length ≤ 2^64

-- Private argument order is hold, request, active from low addresses up.
theorem forwardArguments (n : Nat) (fits : n + 64 < 2^64)
    (pad bp ra active request hold : Word) (cpu : CPU) (tail : List Word) :
    runOps pad forward.before ⟨n + 40, bp, {cpu with stack := ra :: hold :: request :: active :: tail}⟩ =
      some ⟨n, word (n + 32), {cpu with
        rax := hold
        stack := hold :: request :: active :: 0 :: bp :: ra :: hold :: request :: active :: tail}⟩ := by
  simp (disch := decide) [forward, runOps, change, pushAt n, fixedSlot n _ fits, perform,
    List.getElem?_cons_zero]

-- The align-down instruction can expose a word whose contents are
-- unrelated to all arguments or registers.
theorem adapterArguments (n : Nat) (aligned : n % 16 = 0) (fits : n + 88 < 2^64)
    (extra : Bool) (pad bp ra active request hold : Word) (cpu : CPU) (tail : List Word) :
    let stack := ra :: hold :: request :: active :: tail
    runOps pad adapter.before ⟨n + 56 + gap extra, bp, {cpu with stack}⟩ =
      some ⟨n + 48, word (n + 48 + gap extra), {cpu with
        args := sysv active request hold
        rax := hold
        stack := padStack extra pad (bp :: stack)}⟩ := by
  exact arguments3 n aligned fits extra pad bp ra active request hold cpu tail

theorem returns (n : Nat) (fits : n + 32 < 2^64)
    (pad bp ra active request hold : Word) (cpu : CPU) (tail : List Word) :
    let args := hold :: request :: active :: tail
    complete pad forward ⟨n, word (n + 32), {cpu with
      stack := hold :: request :: active :: 0 :: bp :: ra :: args}⟩ =
      some ⟨cpu.rax, ra, n + 48, bp, args⟩ := by
  have p := address (n + 32) fits
  simp (disch := decide) [complete, forward, runOps, change, fixedSlot n _ fits, p, if_neg,
    Nat.add_assoc, Nat.add_sub_add_left, perform, List.getElem?_cons_zero, List.set_cons_zero, finish, observe]
  all_goals omega

def policy (image : Image) (s : State) : Option Reply :=
  if s.rsp % 16 ≠ 8 ∨ s.rsp < 8 * Xeno.subject.stackWords then none else
    observe s (Xeno.execute image.third {s.cpu with skip := 0})

def viaAdapter (i : Image) (pad : Word) :=
  relay i.bridge i.policy i.second adapter pad (policy i)

def invoke (i : Image) (pad : Word) :=
  relay i.entry i.bridge i.first forward pad (viaAdapter i pad)

-- Transfer any result guaranteed by the actual leaf, for arbitrary
-- incoming scratch registers and a caller-owned stack suffix.
def Leaf (active request hold : Word) (post : Word → Prop) : Prop :=
  ∀ cpu : CPU, ∀ ra stack, ∃ v,
    Xeno.execute Xeno.text {cpu with
      args := sysv active request hold
      stack := ra :: stack
      skip := 0} = .returned v ra stack ∧ post v

private theorem entered (n : Nat) (room : 8 * Xeno.subject.stackWords ≤ n + 40)
    (aligned : n % 16 = 0) (i : Image) (loaded : Loaded i)
    (bp ra active request hold : Word) (cpu : CPU) (stack : List Word)
    (post : Word → Prop) (leaf : Leaf active request hold post) :
    ∃ v, policy i ⟨n + 40, bp, {cpu with
      args := sysv active request hold
      stack := ra :: stack}⟩ = some ⟨v, ra, n + 48, bp, stack⟩ ∧ post v := by
  obtain ⟨v, ret, ok⟩ := leaf cpu ra stack
  refine ⟨v, ?_, ok⟩
  have sp : (n + 40) % 16 = 8 := by omega
  simp [policy, sp, Nat.not_lt_of_ge room, loaded.third, ret, observe]
  omega

theorem adapterCall (n : Nat) (room : 8 * Xeno.subject.stackWords ≤ n + 40)
    (aligned : n % 16 = 0) (fits : n + 88 < 2^64)
    (i : Image) (loaded : Loaded i) (extra : Bool) (pad bp ra active request hold : Word)
    (cpu : CPU) (tail : List Word) (post : Word → Prop) (leaf : Leaf active request hold post) :
    let args := hold :: request :: active :: tail
    ∃ v, viaAdapter i pad ⟨n + 56 + gap extra, bp, {cpu with stack := ra :: args}⟩ =
      some ⟨v, ra, n + 64 + gap extra, bp, args⟩ ∧ post v := by
  let args := hold :: request :: active :: tail
  let base := word (n + 48 + gap extra)
  let cont := word (continuation i.bridge adapter)
  obtain ⟨v, ret, ok⟩ := entered n room aligned i loaded base cont active request hold
    {cpu with rax := hold} (padStack extra pad (bp :: ra :: args)) post leaf
  refine ⟨v, ?_, ok⟩
  dsimp only
  unfold viaAdapter relay call resume
  rw [loaded.second, if_neg (fun h => h rfl), adapterArguments n aligned fits extra pad bp ra active request hold cpu tail]
  simp [push, show ¬ n + 48 < 8 by omega]
  rw [ret]
  simp [cont]
  exact adapterReturn n (by omega) extra pad bp ra {cpu with
    args := sysv active request hold
    rax := v} args

private theorem throughForward (n : Nat) (room : 8 * Xeno.subject.stackWords ≤ n + 40)
    (extra : Bool) (aligned : n % 16 = 0) (fits : n + 64 + gap extra + 64 < 2^64)
    (i : Image) (loaded : Loaded i) (pad bp ra active request hold : Word)
    (cpu : CPU) (tail : List Word) (post : Word → Prop) (leaf : Leaf active request hold post) :
    let args := hold :: request :: active :: tail
    let base := n + 64 + gap extra
    ∃ v, invoke i pad ⟨base + 40, bp, {cpu with stack := ra :: args}⟩ =
      some ⟨v, ra, base + 48, bp, args⟩ ∧ post v := by
  let args := hold :: request :: active :: tail
  let base := n + 64 + gap extra
  let cont := word (continuation i.entry forward)
  obtain ⟨v, ret, ok⟩ := adapterCall n room aligned (by omega) i loaded extra pad
    (word (base + 32)) cont active request hold {cpu with rax := hold}
    (0 :: bp :: ra :: args) post leaf
  refine ⟨v, ?_, ok⟩
  dsimp only
  unfold invoke relay call resume
  rw [loaded.first, if_neg (fun h => h rfl),
    forwardArguments (n + 64 + gap extra) fits pad bp ra active request hold cpu tail]
  have next : n + 64 + gap extra - 8 = n + 56 + gap extra := by omega
  simp [push, show ¬ n + 64 + gap extra < 8 by omega, next]
  erw [ret]
  simp [cont]
  exact returns base (by omega) pad bp ra active request hold {cpu with rax := v} tail

-- A reserved 14 words cover both prologues and the six staging slots.
-- The leaf starts at most nine words below the initial stack pointer.
def bytesBelow := 8 * max 14 (9 + Xeno.subject.stackWords)

structure Safe (sp : Nat) (tail : List Word) : Prop where
  aligned : sp % 8 = 0
  enough : bytesBelow ≤ sp
  top : sp + 8 * (4 + tail.length) ≤ 2^64

theorem route (i : Image) (loaded : Loaded i)
    (sp : Nat) (pad bp ra active request hold : Word) (cpu : CPU) (tail : List Word)
    (safe : Safe sp tail) (post : Word → Prop) (leaf : Leaf active request hold post) :
    let args := hold :: request :: active :: tail
    ∃ v, invoke i pad ⟨sp, bp, {cpu with stack := ra :: args}⟩ =
      some ⟨v, ra, sp + 8, bp, args⟩ ∧ post v := by
  obtain ⟨align, enough, top⟩ := safe
  unfold bytesBelow at enough
  obtain ⟨n, extra, aligned, offset⟩ :
      ∃ n extra, n % 16 = 0 ∧ sp = n + 64 + gap extra + 40 := by
    by_cases h : sp % 16 = 0
    · exact ⟨sp - 112, true, by omega, by simp [gap]; omega⟩
    · exact ⟨sp - 104, false, by omega, by simp [gap]; omega⟩
  have step : gap extra ≤ 8 := by cases extra <;> decide
  subst sp
  exact throughForward n (by omega) extra aligned (by omega) i loaded pad bp ra
    active request hold cpu tail post leaf

theorem stackLimit :
    bytesBelow = 200 ∧
    ∀ (offset : Nat), offset ≤ 72 → ∀ (front back : List Xeno.Inst) (s t : CPU),
      Xeno.decode Xeno.text = some (front ++ back) →
      Xeno.run front s = .ok t →
      offset + 8 * t.stack.length ≤ bytesBelow + 8 * s.stack.length := by
  refine ⟨by decide +kernel, ?_⟩
  intro offset bound front back s t decoded run
  have := Xeno.object_correct.1.2.1.2 front back s t decoded run
  unfold bytesBelow
  omega

def Delivers (i : Image) (active request hold : Word) (post : Word → Prop) : Prop :=
  ∀ sp pad bp ra (cpu : CPU) tail, Safe sp tail →
    let args := hold :: request :: active :: tail
    ∃ v, invoke i pad ⟨sp, bp, {cpu with stack := ra :: args}⟩ =
      some ⟨v, ra, sp + 8, bp, args⟩ ∧ post v

def ResultOf (active request hold v : Word) : Prop :=
  v.toInt = if active.toInt < 0 ∨ (active.toInt ≠ 0 ∧ request.toInt ≠ 0) then -1
    else if active.toInt = 0 ∧ hold.toInt ≠ 0 then 1 else 0

def Correct (i : Image) : Prop :=
  ∀ active request hold, Delivers i active request hold (ResultOf active request hold)

theorem result (i : Image) (loaded : Loaded i) : Correct i := by
  intro active request hold sp pad bp ra cpu tail safe
  exact route i loaded sp pad bp ra active request hold cpu tail safe _
    (Xeno.loanResult (sysv active request hold))

def DecisionOf (q : Loan) (xs : List Loan) (hold v : Word) : Prop :=
  (v.toInt = -1 ↔ conflicts q xs = true) ∧
  (v.toInt = 1 ↔ hold.toInt ≠ 0 ∧ ∀ prior ∈ xs, prior.root ≠ q.root) ∧
  (v.toInt = 0 ∨ v.toInt = 1 ∨ v.toInt = -1)

def Checks (i : Image) : Prop :=
  ∀ (q : Loan) (xs : List Loan) (active request hold : Word),
    Compatible xs → active.toInt = slot q.root (compact xs) →
    (request.toInt ≠ 0 ↔ q.exclusive = true) →
    Delivers i active request hold (DecisionOf q xs hold)

theorem decision (i : Image) (loaded : Loaded i) : Checks i := by
  intro q xs active request hold compatible present decoded sp pad bp ra cpu tail safe
  apply route i loaded sp pad bp ra active request hold cpu tail safe
  intro initial ret stack
  exact Borrow.loanDecision q xs compatible (sysv active request hold)
    initial ret stack present decoded

end Borrow.Adapter
