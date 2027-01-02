
namespace Borrow.Adapter
open Xeno

structure Site where
  pc : Nat
  code : List Nat

def setup : List Op := [.push, .move 0, .push, .load false 24]
def branch := [0x48, 0x85, 0xc0, 0x0f, 0x84, 9, 0, 0, 0]
def writeFlag : List Op := [.move 1, .save 24]
def place : List Op := [.read 16, .push, .read 24, .push, .load false 16, .push]
def collect : List Op := [.discard, .push]

def sitePrefix :=
  setup.flatMap Op.bytes ++ branch ++ writeFlag.flatMap Op.bytes ++ place.flatMap Op.bytes

def Site.target (s : Site) :=
  callTarget s.pc sitePrefix (collect.flatMap Op.bytes) s.code

def Site.next (s : Site) := s.pc + sitePrefix.length + 5

abbrev Sites (i : Image) (all : List Site) : Prop :=
  all.length = 6 ∧ all.Pairwise (fun a b => a.pc + a.code.length ≤ b.pc) ∧
    ∀ s ∈ all, s.target = some i.entry ∧ i.entry + i.first.length ≤ s.pc ∧
      s.pc + s.code.length ≤ i.bridge

-- At the first PUSH the slot read from the vector is in RAX. RBP is
-- one word above RSP. The result slot, outer frame and caller suffix are
-- arbitrary. The exclusive argument is tested as a full machine word.
structure Caller where
  active : Word
  exclusive : Word
  hold : Word
  localResult : Word
  oldBP : Word
  returnPC : Word
  tail : List Word

def Caller.frame (f : Caller) :=
  f.localResult :: f.oldBP :: f.returnPC :: f.hold :: f.exclusive :: f.tail

def Caller.request (f : Caller) : Word :=
  if f.exclusive.toInt = 0 then 0 else 1

theorem Caller.requested (f : Caller) : f.request.toInt ≠ 0 ↔ f.exclusive.toInt ≠ 0 := by
  by_cases h : f.exclusive.toInt = 0 <;> simp [Caller.request, h]

def Caller.locals (f : Caller) := f.request :: f.active :: f.frame

def beginSite (f : Caller) (sp : Nat) (cpu : CPU) : State :=
  ⟨sp, word (sp + 8), {cpu with rax := f.active, stack := f.frame}⟩

def chooseFlag (pad : Word) (s : State) : Option State := do
  let code ← Xeno.decode branch
  match Xeno.run code {s.cpu with skip := 0} with
  | .error _ => none
  | .ok cpu =>
    let next := {s with cpu := {cpu with skip := 0}}
    if cpu.skip = 0 then runOps pad writeFlag next else
    if cpu.skip = (writeFlag.flatMap Op.bytes).length then some next else none

def arrange (pad : Word) (s : State) : Option State := do
  let pre ← runOps pad setup s
  let ready ← chooseFlag pad pre
  runOps pad place ready

private theorem atFlag (n : Nat) (fits : n + 80 < 2^64) (f : Caller) (pad : Word) (cpu : CPU) :
    runOps pad setup (beginSite f (n + 48) cpu) =
      some ⟨n + 32, word (n + 56), {cpu with
        rax := f.exclusive
        stack := 0 :: f.active :: f.frame}⟩ := by
  have p := address (n + 56) (by omega)
  simp (disch := omega) [setup, beginSite, runOps, change, push, if_neg, atBase, p, perform,
    Caller.frame, Nat.add_assoc, Nat.add_sub_add_left, Nat.add_sub_cancel_left, Int.toNat_add,
    List.getElem?_cons_zero]
  rfl

private theorem flag (n : Nat) (fits : n + 80 < 2^64)
    (f : Caller) (pad : Word) (cpu : CPU) :
    chooseFlag pad ⟨n + 32, word (n + 56), {cpu with
      rax := f.exclusive
      stack := 0 :: f.active :: f.frame}⟩ =
    some ⟨n + 32, word (n + 56), {cpu with
      rax := f.request
      flags := flagsAfter f.exclusive f.exclusive.toInt
      stack := f.locals
      skip := 0}⟩ := by
  have decoded : Xeno.decode branch = some [.test, .jz 9] := rfl
  have p := address (n + 56) (by omega)
  have slot : ((n : Int) + 56 + -24).toNat = n + 32 := by omega
  by_cases zero : f.exclusive.toInt = 0
  · have eq : f.exclusive = 0 := BitVec.eq_of_toInt_eq zero
    simp [chooseFlag, decoded, Xeno.run, Xeno.step, perform, eq, flagsAfter, Caller.locals, Caller.request,
      writeFlag, Op.bytes]
  · simp (disch := omega) [chooseFlag, decoded, Xeno.run, Xeno.step, perform, zero, flagsAfter, Caller.locals,
      Caller.request, runOps, writeFlag, change, atBase, p, slot, if_neg, List.set_cons_zero]
    rfl

private theorem placed (n : Nat) (fits : n + 80 < 2^64)
    (f : Caller) (pad : Word) (cpu : CPU) :
    runOps pad place ⟨n + 32, word (n + 56), {cpu with stack := f.locals}⟩ =
    some ⟨n + 8, word (n + 56), {cpu with
      rax := f.hold
      stack := f.hold :: f.request :: f.active :: f.locals}⟩ := by
  have p := address (n + 56) (by omega)
  have active : ((n : Int) + 56 + -16).toNat = n + 40 := by omega
  have request : ((n : Int) + 56 + -24).toNat = n + 32 := by omega
  simp (disch := omega) [place, runOps, change, push, if_neg, atBase, p, perform, active, request,
    Caller.locals, Caller.frame, Nat.add_assoc, Nat.add_sub_add_left, Nat.add_sub_cancel_left,
    Int.toNat_add, List.getElem?_cons_zero]

def preparedCPU (f : Caller) (cpu : CPU) : CPU := {cpu with
  rax := f.hold
  flags := flagsAfter f.exclusive f.exclusive.toInt
  stack := f.hold :: f.request :: f.active :: f.locals
  skip := 0}

theorem siteArguments (n : Nat) (fits : n + 80 < 2^64)
    (f : Caller) (pad : Word) (cpu : CPU) :
    arrange pad (beginSite f (n + 48) cpu) =
      some ⟨n + 8, word (n + 56), preparedCPU f cpu⟩ := by
  unfold arrange
  rw [atFlag n fits f pad cpu]
  simp only [bind, Option.bind]
  rw [flag n fits f pad cpu]
  exact placed n fits f pad {cpu with
    rax := f.request
    flags := flagsAfter f.exclusive f.exclusive.toInt
    skip := 0}

def runSite (i : Image) (s : Site) (pad : Word) (initial : State) : Option Reply := do
  if s.target ≠ some i.entry then none else
    let before ← arrange pad initial
    let after ← call (word s.next) (invoke i pad) before
    let final ← runOps pad collect after
    let pc := s.next + (collect.flatMap Op.bytes).length
    return ⟨final.cpu.rax, word pc, final.rsp, final.rbp, final.cpu.stack⟩

structure SiteSafe (sp : Nat) (f : Caller) : Prop where
  aligned : sp % 8 = 0
  enough : 48 + bytesBelow ≤ sp
  top : sp + 8 * f.frame.length ≤ 2^64

def DeliversAt (i : Image) (s : Site) (f : Caller) (post : Word → Prop) : Prop :=
  ∀ sp pad cpu, SiteSafe sp f →
    ∃ v, runSite i s pad (beginSite f sp cpu) =
      some ⟨v, word (s.pc + 57), sp - 24, word (sp + 8), v :: f.locals⟩ ∧ post v

theorem siteCall (i : Image) (s : Site) (target : s.target = some i.entry)
    (f : Caller) (post : Word → Prop) (delivery : Delivers i f.active f.request f.hold post) :
    DeliversAt i s f post := by
  intro sp pad cpu safe
  obtain ⟨align, enough, top⟩ := safe
  obtain ⟨n, rfl⟩ : ∃ n, sp = n + 48 := ⟨sp - 48, by omega⟩
  simp only [Caller.frame, List.length_cons] at top
  have room : Safe n f.locals := by
    constructor
    · omega
    · omega
    · simp only [Caller.locals, Caller.frame, List.length_cons]
      omega
  obtain ⟨v, ret, ok⟩ := delivery n pad (word (n + 56)) (word s.next) (preparedCPU f cpu) f.locals room
  refine ⟨v, ?_, ok⟩
  unfold runSite call
  rw [target, if_neg (fun h => h rfl), siteArguments n (by omega) f pad cpu]
  simp [push, show ¬ n + 8 < 8 by omega]
  erw [ret]
  simp [collect, runOps, change, push, show ¬ n + 8 + 24 < 8 by omega]
  rfl

end Borrow.Adapter
