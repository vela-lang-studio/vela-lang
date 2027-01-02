
namespace Xeno.ABI

-- Both routines have straight-line code, one E8 rel32 and a RET.
-- Match only their operand forms, including the zero-length jump.
inductive Op where
  | pushBP | setBP | pushZero | push | align | clear
  | load (wide : Bool) (offset : Nat)
  | store (offset : Nat)
  | pop (r : Arg)
  | discard | discardPair | save (offset : Nat) | jump | read (offset : Nat) | leave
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
  | .discardPair => [0x48, 0x81, 0xc4, 16, 0, 0, 0]
  | .save n => [0x48, 0x89, 0x45, 256 - n]
  | .jump => [0xe9, 0, 0, 0, 0]
  | .read n => [0x48, 0x8b, 0x45, 256 - n]
  | .move n => [0xb8, n, 0, 0, 0]
  | .leave => [0xc9]

structure Body where
  before : List Op
  after : List Op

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
  | .discardPair =>
    match s.cpu.stack with
    | _ :: _ :: tail => some {s with rsp := s.rsp + 16, cpu := {s.cpu with stack := tail}}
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

def sysv (a b c : Word) : Inputs
  | .rdi => a
  | .rsi => b
  | .rdx => c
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

private theorem restoreSlots (n : Nat) (pad bp a b c : Word) (cpu : CPU) :
    runOps pad restore ⟨n, bp, {cpu with stack := a :: b :: c :: 0 :: 0 :: 0 :: cpu.stack}⟩ =
      some ⟨n + 48, bp, {cpu with args := sysv a b c}⟩ := by
  simp [restore, runOps, change]
  funext r
  cases r <;> rfl

private theorem transferSlots (n : Nat) (fits : n + 88 < 2^64) (extra : Bool)
    (pad bp ra a b c : Word) (cpu : CPU) (tail : List Word) :
    let stack := padStack extra pad (bp :: ra :: c :: b :: a :: tail)
    let base := word (n + 48 + gap extra)
    runOps pad transfer ⟨n, base, {cpu with stack := 0 :: 0 :: 0 :: 0 :: 0 :: 0 :: stack}⟩ =
      some ⟨n, base, {cpu with
        rax := c
        stack := a :: b :: c :: 0 :: 0 :: 0 :: stack}⟩ := by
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
theorem arguments3 (n : Nat) (aligned : n % 16 = 0) (fits : n + 88 < 2^64)
    (extra : Bool) (pad bp ra a b c : Word) (cpu : CPU) (tail : List Word) :
    let stack := ra :: c :: b :: a :: tail
    runOps pad adapter.before ⟨n + 56 + gap extra, bp, {cpu with stack}⟩ =
      some ⟨n + 48, word (n + 48 + gap extra), {cpu with
        args := sysv a b c
        rax := c
        stack := padStack extra pad (bp :: stack)}⟩ := by
  dsimp only
  simp only [adapter, sequence]
  rw [alignment n aligned]
  simp only [Option.bind, reserveSlots]
  rw [transferSlots n fits extra pad bp ra a b c {cpu with rax := 0} tail]
  simp only [Option.bind]
  exact restoreSlots n pad _ a b c {cpu with
    rax := c
    stack := padStack extra pad (bp :: ra :: c :: b :: a :: tail)}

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

theorem adapterReturn (n : Nat) (fits : n + 56 < 2^64) (extra : Bool)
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

-- Every call pushes its actual continuation. A missing return, a wrong
-- destination or a mismatched return address yields no successful result.
def resume (s : State) (ra : Word) (reply : Reply) : Option State :=
  if reply.pc ≠ ra then none else
    some ⟨reply.rsp, reply.rbp, {s.cpu with rax := reply.value, stack := reply.stack}⟩

def call (ra : Word) (callee : State → Option Reply) (s : State) : Option State := do
  let entry ← push s ra
  let reply ← callee entry
  resume s ra reply

def relay (pc target : Nat) (bytes : List Nat) (b : Body) (pad : Word)
    (callee : State → Option Reply) (s : State) : Option Reply := do
  if destination pc b bytes ≠ some target then none else
    let before ← runOps pad b.before s
    let after ← call (word (continuation pc b)) callee before
    complete pad b after

end Xeno.ABI
