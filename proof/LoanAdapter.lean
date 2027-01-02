
namespace Borrow.Adapter
open Xeno

-- Both routines have straight-line code, one E8 rel32 and a RET.
-- Match only their operand forms, including the zero-length jump.
inductive Op where
  | pushBP | setBP | pushZero | push | align | clear
  | load (wide : Bool) (offset : Nat)
  | store (offset : Nat)
  | pop (r : Arg)
  | discard | save (offset : Nat) | jump | read (offset : Nat) | leave
  | move (imm : Nat)

def Op.bytes : Op → List Nat
  | .pushBP => [0x55]
  | .setBP => [0x48, 0x89, 0xe5]
  | .pushZero => [0x6a, 0]
  | .push => [0x50]
  | .align => [0x48, 0x83, 0xe4, 0xf0]
  | .clear => [0x31, 0xc0]
  | .load false n => [0x48, 0x8b, 0x45, n]
  | .load true n => [0x48, 0x8b, 0x85, n, 0, 0, 0]
  | .store n => [0x48, 0x89, 0x84, 0x24, n, 0, 0, 0]
  | .pop .rdi => [0x5f]
  | .pop .rsi => [0x5e]
  | .pop .rdx => [0x5a]
  | .pop .rcx => [0x59]
  | .pop .r8 => [0x41, 0x58]
  | .pop .r9 => [0x41, 0x59]
  | .discard => [0x48, 0x81, 0xc4, 24, 0, 0, 0]
  | .save n => [0x48, 0x89, 0x45, 256 - n]
  | .jump => [0xe9, 0, 0, 0, 0]
  | .read n => [0x48, 0x8b, 0x45, 256 - n]
  | .move n => [0xb8, n, 0, 0, 0]
  | .leave => [0xc9]

structure Body where
  before : List Op
  after : List Op

def forward : Body := ⟨[.pushBP, .setBP, .pushZero, .load false 32, .push,
  .load false 24, .push, .load false 16, .push], [.discard, .save 8, .jump, .read 8, .leave]⟩

def reserve : List Op := [.clear, .push, .push, .push, .push, .push, .push]
def transfer : List Op := [.load true 32, .store 0, .load true 24, .store 8, .load true 16, .store 16]
def restore : List Op := [.pop .rdi, .pop .rsi, .pop .rdx, .pop .rcx, .pop .r8, .pop .r9]

def adapter : Body := ⟨[.pushBP, .setBP, .align] ++ reserve ++ transfer ++ restore, [.leave]⟩

def continuation (pc : Nat) (b : Body) : Nat := pc + (b.before.flatMap Op.bytes).length + 5

def callTarget (pc : Nat) (head tail code : List Nat) : Option Nat :=
  match (code.drop head.length).take 5 with
  | [0xe8, x, y, z, w] =>
    let disp := [x, y, z, w]
    let target := ((pc + head.length + 5 : Nat) : Int) + ((littleEndian disp).setWidth 32).toInt
    if x < 256 ∧ y < 256 ∧ z < 256 ∧ w < 256 ∧
        code = head ++ [0xe8, x, y, z, w] ++ tail ∧
        pc + code.length ≤ 2^64 ∧ 0 ≤ target ∧ target < 2^64
      then some target.toNat else none
  | _ => none

def destination (pc : Nat) (b : Body) : List Nat → Option Nat :=
  callTarget pc (b.before.flatMap Op.bytes) (b.after.flatMap Op.bytes ++ [0xc3])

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

-- RSP is a byte address. The head of the stack denotes [RSP]. Neither
-- routine branches on the flags clobbered by arithmetic or by a call.
structure State where
  rsp : Nat
  rbp : Word
  cpu : CPU

def word (p : Nat) : Word := BitVec.ofNat 64 p

theorem address (p : Nat) (h : p < 2^64) : (word p).toNat = p :=
  Nat.mod_eq_of_lt h

def push (s : State) (v : Word) : Option State :=
  if s.rsp < 8 then none else
    some {s with rsp := s.rsp - 8, cpu := {s.cpu with stack := v :: s.cpu.stack}}

def register (a : Inputs) (r : Arg) (v : Word) : Inputs :=
  fun x => match r, x with
    | .rdi, .rdi | .rsi, .rsi | .rdx, .rdx | .rcx, .rcx | .r8, .r8 | .r9, .r9 => v
    | _, _ => a x

def atBase (s : State) (disp : Int) (op : Nat → Xeno.Inst) : Option State :=
  let addr := (s.rbp.toNat : Int) + disp
  if addr < s.rsp ∨ 2^64 ≤ addr then none else
    match Xeno.perform s.cpu (op (addr.toNat - s.rsp)) with
    | .ok cpu => some {s with cpu}
    | .error _ => none

def change (pad : Word) (s : State) : Op → Option State
  | .pushBP => push s s.rbp
  | .setBP => some {s with rbp := word s.rsp}
  | .pushZero => push s 0
  | .push => push s s.cpu.rax
  | .align =>
    if s.rsp % 16 = 0 then some s else
    if s.rsp % 16 = 8 then push s pad else none
  | .clear => some {s with cpu := {s.cpu with rax := 0}}
  | .load _ n => atBase s n .readStack
  | .store n =>
    match Xeno.perform s.cpu (.writeStack n) with
    | .ok cpu => some {s with cpu}
    | .error _ => none
  | .pop r =>
    match s.cpu.stack with
    | [] => none
    | v :: tail =>
      some {s with
        rsp := s.rsp + 8
        cpu := {s.cpu with args := register s.cpu.args r v, stack := tail}}
  | .discard =>
    match s.cpu.stack with
    | _ :: _ :: _ :: tail => some {s with rsp := s.rsp + 24, cpu := {s.cpu with stack := tail}}
    | _ => none
  | .save n => atBase s (-(n : Int)) .writeStack
  | .jump => some s
  | .read n => atBase s (-(n : Int)) .readStack
  | .move n => some {s with cpu := {s.cpu with rax := word n}}
  | .leave =>
    let n := s.rbp.toNat - s.rsp
    if s.rbp.toNat < s.rsp ∨ n % 8 ≠ 0 then none else
      match s.cpu.stack.drop (n / 8) with
      | [] => none
      | old :: tail =>
        some ⟨s.rbp.toNat + 8, old, {s.cpu with stack := tail}⟩

def runOps (pad : Word) : List Op → State → Option State
  | [], s => some s
  | op :: rest, s => (change pad s op).bind (runOps pad rest)

-- A common origin leaves only fixed byte offsets to check at each stack operation.
theorem pushAt (n sp : Nat) (bp v : Word) (cpu : CPU) (room : 8 ≤ sp) :
    push ⟨n + sp, bp, cpu⟩ v =
      some ⟨n + (sp - 8), bp, {cpu with stack := v :: cpu.stack}⟩ := by
  simp only [push, if_neg (show ¬n + sp < 8 by omega), Nat.add_sub_assoc room]

theorem fixedSlot (n bound : Nat) (fits : n + bound < 2^64)
    (sp bp : Nat) (delta : Int) (op : Nat → Xeno.Inst) (cpu : CPU)
    (room : bp ≤ bound ∧ sp ≤ (bp : Int) + delta ∧ (bp : Int) + delta ≤ bound) :
    atBase ⟨n + sp, word (n + bp), cpu⟩ delta op =
      match perform cpu (op (((bp : Int) + delta).toNat - sp)) with
      | .ok next => some ⟨n + sp, word (n + bp), next⟩
      | .error _ => none := by
  have p := address (n + bp) (by omega)
  simp only [atBase, p]
  rw [if_neg (by omega)]
  rw [show (((n + bp : Nat) : Int) + delta).toNat - (n + sp) =
    ((bp : Int) + delta).toNat - sp by omega]

-- Private argument order is hold, request, active from low addresses up.
theorem forwardArguments (n : Nat) (fits : n + 64 < 2^64)
    (pad bp ra active request hold : Word) (cpu : CPU) (tail : List Word) :
    runOps pad forward.before ⟨n + 40, bp, {cpu with stack := ra :: hold :: request :: active :: tail}⟩ =
      some ⟨n, word (n + 32), {cpu with
        rax := hold
        stack := hold :: request :: active :: 0 :: bp :: ra :: hold :: request :: active :: tail}⟩ := by
  simp (disch := decide) [forward, runOps, change, pushAt n, fixedSlot n _ fits, perform,
    List.getElem?_cons_zero]

def sysv (active request hold : Word) : Inputs
  | .rdi => active
  | .rsi => request
  | .rdx => hold
  | _ => 0

def gap (extra : Bool) := if extra then 8 else 0

def padStack (extra : Bool) (pad : Word) (stack : List Word) :=
  if extra then pad :: stack else stack

private theorem sequence (pad : Word) (a b : List Op) (s : State) :
    runOps pad (a ++ b) s = (runOps pad a s).bind (runOps pad b) := by
  induction a generalizing s with
  | nil => rfl
  | cons op rest ih =>
    rw [List.cons_append, runOps, runOps]
    cases change pad s op with
    | none => rfl
    | some t => exact ih t

private theorem reserveSlots (n : Nat) (pad bp : Word) (cpu : CPU) :
    runOps pad reserve ⟨n + 48, bp, cpu⟩ =
      some ⟨n, bp, {cpu with rax := 0, stack := 0 :: 0 :: 0 :: 0 :: 0 :: 0 :: cpu.stack}⟩ := by
  rfl

private theorem restoreSlots (n : Nat) (pad bp active request hold : Word) (cpu : CPU) :
    runOps pad restore ⟨n, bp, {cpu with stack := active :: request :: hold :: 0 :: 0 :: 0 :: cpu.stack}⟩ =
      some ⟨n + 48, bp, {cpu with args := sysv active request hold}⟩ := by
  simp [restore, runOps, change]
  funext r
  cases r <;> rfl

private theorem transferSlots (n : Nat) (fits : n + 88 < 2^64) (extra : Bool)
    (pad bp ra active request hold : Word) (cpu : CPU) (tail : List Word) :
    let stack := padStack extra pad (bp :: ra :: hold :: request :: active :: tail)
    let base := word (n + 48 + gap extra)
    runOps pad transfer ⟨n, base, {cpu with stack := 0 :: 0 :: 0 :: 0 :: 0 :: 0 :: stack}⟩ =
      some ⟨n, base, {cpu with
        rax := hold
        stack := active :: request :: hold :: 0 :: 0 :: 0 :: stack}⟩ := by
  have slot := fixedSlot n _ fits 0
  simp only [Nat.add_zero, Nat.sub_zero] at slot
  cases extra <;>
    simp (disch := decide) [transfer, gap, padStack, runOps, change, slot, perform,
      Nat.add_assoc, List.getElem?_cons_zero, List.set_cons_zero, List.set_cons_succ]

private theorem alignment (n : Nat) (aligned : n % 16 = 0)
    (extra : Bool) (pad bp : Word) (cpu : CPU) :
    runOps pad [.pushBP, .setBP, .align] ⟨n + 56 + gap extra, bp, cpu⟩ =
      some ⟨n + 48, word (n + 48 + gap extra),
        {cpu with stack := padStack extra pad (bp :: cpu.stack)}⟩ := by
  have noPad : (n + 48) % 16 = 0 := by omega
  have padOne : (n + 56) % 16 = 8 := by omega
  cases extra <;>
    simp (disch := decide) [gap, padStack, runOps, change, pushAt n, noPad, padOne, Nat.add_assoc]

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
  dsimp only
  simp only [adapter, sequence]
  rw [alignment n aligned]
  simp only [Option.bind, reserveSlots]
  rw [transferSlots n fits extra pad bp ra active request hold {cpu with rax := 0} tail]
  simp only [Option.bind]
  exact restoreSlots n pad _ active request hold {cpu with
    rax := hold
    stack := padStack extra pad (bp :: ra :: hold :: request :: active :: tail)}

-- RBP is outside the certified leaf's register set. Its RET reports
-- the residual stack, from which the caller reconstructs RSP.
structure Reply where
  value : Word
  pc : Word
  rsp : Nat
  rbp : Word
  stack : List Word

def observe (s : State) : Stop → Option Reply
  | .returned v ra stack =>
    some ⟨v, ra, s.rsp + 8 * s.cpu.stack.length - 8 * stack.length, s.rbp, stack⟩
  | _ => none

def finish (s : State) : Option Reply :=
  match Xeno.perform s.cpu .ret with
  | .error stop => observe s stop
  | .ok _ => none

def complete (pad : Word) (b : Body) (s : State) : Option Reply :=
  (runOps pad b.after s).bind finish

private theorem adapterReturn (n : Nat) (fits : n + 56 < 2^64) (extra : Bool)
    (pad bp ra : Word) (cpu : CPU) (tail : List Word) :
    complete pad adapter ⟨n + 48, word (n + 48 + gap extra), {cpu with
      stack := padStack extra pad (bp :: ra :: tail)}⟩ =
      some ⟨cpu.rax, ra, n + 64 + gap extra, bp, tail⟩ := by
  have p := address (n + 48) (by omega)
  have q := address (n + 56) fits
  cases extra <;>
    simp (disch := omega) [complete, adapter, runOps, change, gap, padStack, p, q, if_neg,
      Nat.add_assoc, Nat.add_sub_cancel_left, finish, perform, observe]
  all_goals omega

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

-- Every call pushes its actual continuation. A missing return, a wrong
-- destination or a mismatched return address yields no successful result.
def call (ra : Word) (callee : State → Option Reply) (s : State) : Option State := do
  let entry ← push s ra
  let reply ← callee entry
  if reply.pc ≠ ra then none else
    some ⟨reply.rsp, reply.rbp, {s.cpu with rax := reply.value, stack := reply.stack}⟩

def relay (pc target : Nat) (bytes : List Nat) (b : Body) (pad : Word)
    (callee : State → Option Reply) (s : State) : Option Reply := do
  if destination pc b bytes ≠ some target then none else
    let before ← runOps pad b.before s
    let after ← call (word (continuation pc b)) callee before
    complete pad b after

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
  unfold viaAdapter relay call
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
  unfold invoke relay call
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
