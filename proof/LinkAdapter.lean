
namespace Xeno.ABI

def transfer2 : List Op := [.load true 24, .store 0, .load true 16, .store 8]
def adapter2 : Body := ⟨[.pushBP, .setBP, .align] ++ reserve ++ transfer2 ++ restore, [.leave]⟩

private theorem transferPair (n : Nat) (extra : Bool) (fits : n + 72 + gap extra < 2^64)
    (pad bp ra a b : Word) (cpu : CPU) (tail : List Word) :
    let stack := padStack extra pad (bp :: ra :: b :: a :: tail)
    let base := word (n + 48 + gap extra)
    runOps pad transfer2 ⟨n, base, {cpu with stack := 0 :: 0 :: 0 :: 0 :: 0 :: 0 :: stack}⟩ =
      some ⟨n, base, {cpu with
        rax := b
        stack := a :: b :: 0 :: 0 :: 0 :: 0 :: stack}⟩ := by
  have slot := fixedSlot n _ (show n + (72 + gap extra) < 2^64 by omega) 0
  simp only [Nat.add_zero, Nat.sub_zero] at slot
  cases extra <;>
    simp (disch := decide) [transfer2, gap, padStack, runOps, change, slot, perform,
      Nat.add_assoc, List.getElem?_cons_zero, List.set_cons_zero, List.set_cons_succ]

theorem arguments2 (n : Nat) (aligned : n % 16 = 0) (extra : Bool)
    (fits : n + 72 + gap extra < 2^64) (pad bp ra a b : Word) (cpu : CPU) (tail : List Word) :
    let stack := ra :: b :: a :: tail
    runOps pad adapter2.before ⟨n + 56 + gap extra, bp, {cpu with stack}⟩ =
      some ⟨n + 48, word (n + 48 + gap extra), {cpu with
        args := sysv a b 0
        rax := b
        stack := padStack extra pad (bp :: stack)}⟩ := by
  dsimp only
  simp only [adapter2, sequence]
  rw [alignment n aligned]
  simp only [Option.bind, reserveSlots]
  rw [transferPair n extra fits pad bp ra a b {cpu with rax := 0} tail]
  simp only [Option.bind]
  exact restoreSlots n pad _ a b 0 {cpu with
    rax := b
    stack := padStack extra pad (bp :: ra :: b :: a :: tail)}

end Xeno.ABI

namespace Xeno.LinkCall
open Xeno.ABI

inductive Kind where | pair | triple
def Kind.body : Kind → Body | .pair => adapter2 | .triple => adapter
def Kind.collect : Kind → List ABI.Op
  | .pair => [.discardPair, .push]
  | .triple => [.discard, .push]

inductive Args : Kind → Type where
  | pair (a b : Word) : Args .pair
  | triple (a b c : Word) : Args .triple

def Args.words : {k : Kind} → Args k → List Word
  | _, .pair a b => [b, a]
  | _, .triple a b c => [c, b, a]

def Args.regs : {k : Kind} → Args k → Inputs
  | _, .pair a b => sysv a b 0
  | _, .triple a b c => sysv a b c

def Args.last : {k : Kind} → Args k → Word
  | _, .pair _ b => b
  | _, .triple _ _ c => c

structure Image where
  bridge : Nat
  target : Nat
  code : List Nat
  text : List Nat

structure Site where
  pc : Nat
  code : List Nat

def Site.target (s : Site) (k : Kind) :=
  callTarget s.pc [] (k.collect.flatMap ABI.Op.bytes) s.code

structure Loaded (i : Image) (k : Kind) : Prop where
  target : destination i.bridge k.body i.code = some i.target
  text : i.text = Xeno.text
  placed : i.bridge + i.code.length ≤ i.target ∧ i.target + i.text.length ≤ 2^64

-- At most eight words down for staging and three for entering the leaf
-- (saved RBP, optional padding and CALL). Entry to the adapter is the origin.
def bytesBelow := 8 * max 8 (3 + Xeno.subject.stackWords)

theorem stackLimit (offset : Nat) (bound : offset ≤ 24) (front back : List Xeno.Inst)
    (s t : CPU) (decoded : Xeno.decode Xeno.text = some (front ++ back))
    (run : Xeno.run front s = .ok t) :
    offset + 8 * t.stack.length ≤ bytesBelow + 8 * s.stack.length := by
  have := Xeno.object_correct.1.2.1.2 front back s t decoded run
  unfold bytesBelow
  omega

abbrev Sites (i : Image) (k : Kind) (all : List Site) (count budget : Nat) : Prop :=
  bytesBelow = budget ∧ all.length = count ∧
    all.Pairwise (fun a b => a.pc + a.code.length ≤ b.pc) ∧
    ∀ s ∈ all, s.target k = some i.bridge ∧ s.pc + s.code.length ≤ i.bridge ∧ s.pc + 13 < 2^64

-- Propagate a real trap separately from a bad instruction, missing stack
-- slot, wrong destination, misaligned entry, or wrong return address.
inductive Fault where | trap | invalid

def need {α : Type} : Option α → Except Fault α
  | some x => .ok x
  | none => .error .invalid

def invoke (ra : Word) (callee : State → Except Fault Reply) (s : State) : Except Fault State := do
  let entry ← need (push s ra)
  let reply ← callee entry
  need (resume s ra reply)

def runLeaf (i : Image) (s : State) : Except Fault Reply :=
  if s.rsp % 16 ≠ 8 ∨ s.rsp < 8 * Xeno.subject.stackWords then .error .invalid else
    match Xeno.execute i.text {s.cpu with skip := 0} with
    | .trap => .error .trap
    | stop => need (observe s stop)

def runAdapter (i : Image) (k : Kind) (pad : Word) (s : State) : Except Fault Reply := do
  if destination i.bridge k.body i.code ≠ some i.target then .error .invalid else
    let before ← need (runOps pad k.body.before s)
    let after ← invoke (word (continuation i.bridge k.body)) (runLeaf i) before
    need (complete pad k.body after)

def runSite (i : Image) (k : Kind) (s : Site) (pad : Word) (initial : State) : Except Fault Reply := do
  if s.target k ≠ some i.bridge then .error .invalid else
    let after ← invoke (word (s.pc + 5)) (runAdapter i k pad) initial
    let final ← need (runOps pad k.collect after)
    let pc := s.pc + 5 + (k.collect.flatMap ABI.Op.bytes).length
    if pc < 2^64 ∧ final.rsp + 8 < 2^64 then
      return ⟨final.cpu.rax, word pc, final.rsp, final.rbp, final.cpu.stack⟩
    else .error .invalid

inductive Outcome where
  | returns (post : Word → Prop)
  | traps

def Outcome.holds {α : Type} (out : Outcome) (actual trap : α) (ret : Word → α) : Prop :=
  match out with
  | .returns post => ∃ v, actual = ret v ∧ post v
  | .traps => actual = trap

private theorem propagate {α β : Type} {out : Outcome} {x tx : α} {rx : Word → α}
    {y ty : β} {ry : Word → β} (inner : out.holds x tx rx)
    (trap : x = tx → y = ty) (ret : ∀ v, x = rx v → y = ry v) :
    out.holds y ty ry := by
  cases out with
  | traps => exact trap inner
  | returns post =>
    obtain ⟨v, h, ok⟩ := inner
    exact ⟨v, ret v h, ok⟩

def Leaf (args : Inputs) (out : Outcome) : Prop :=
  ∀ (cpu : CPU) ra stack, out.holds
    (Xeno.execute Xeno.text {cpu with args, stack := ra :: stack, skip := 0}) .trap
    (fun v => .returned v ra stack)

private theorem pass {k : Kind} (args : Args k)
    (n : Nat) (extra : Bool) (aligned : n % 16 = 0)
    (pad bp ra : Word) (cpu : CPU) (tail : List Word)
    (fits : n + 56 + gap extra + 8 * (ra :: (args.words ++ tail)).length ≤ 2^64) :
    let stack := ra :: (args.words ++ tail)
    runOps pad k.body.before ⟨n + 56 + gap extra, bp, {cpu with stack}⟩ =
      some ⟨n + 48, word (n + 48 + gap extra), {cpu with
        args := args.regs
        rax := args.last
        stack := padStack extra pad (bp :: stack)}⟩ := by
  cases args with
  | pair a b =>
    simp only [Args.words, List.length_cons, List.length_append, List.length_nil] at fits
    exact arguments2 n aligned extra (by omega) pad bp ra a b cpu tail
  | triple a b c =>
    simp only [Args.words, List.length_cons, List.length_append, List.length_nil] at fits
    exact arguments3 n aligned (by omega) extra pad bp ra a b c cpu tail

-- LEAVE and RET are identical in both adapters.
private theorem leave (k : Kind) (n : Nat) (fits : n + 56 < 2^64) (extra : Bool)
    (pad bp ra : Word) (cpu : CPU) (tail : List Word) :
    complete pad k.body ⟨n + 48, word (n + 48 + gap extra), {cpu with
      stack := padStack extra pad (bp :: ra :: tail)}⟩ =
      some ⟨cpu.rax, ra, n + 64 + gap extra, bp, tail⟩ := by
  cases k <;> exact adapterReturn n fits extra pad bp ra cpu tail

structure Safe (sp : Nat) (stack : List Word) : Prop where
  aligned : sp % 8 = 0
  enough : bytesBelow ≤ sp
  top : sp + 8 * stack.length ≤ 2^64

theorem adapterCorrect {k : Kind} (i : Image) (loaded : Loaded i k)
    (args : Args k) (out : Outcome) (leaf : Leaf args.regs out)
    (sp : Nat) (pad bp ra : Word) (cpu : CPU) (tail : List Word)
    (safe : Safe sp (ra :: (args.words ++ tail))) :
    out.holds (runAdapter i k pad ⟨sp, bp, {cpu with stack := ra :: (args.words ++ tail)}⟩)
      (.error .trap) (fun v => .ok ⟨v, ra, sp + 8, bp, args.words ++ tail⟩) := by
  obtain ⟨align, enough, top⟩ := safe
  unfold bytesBelow at enough
  obtain ⟨n, extra, aligned, rfl⟩ :
      ∃ n extra, n % 16 = 0 ∧ sp = n + 56 + gap extra := by
    by_cases h : sp % 16 = 0
    · exact ⟨sp - 64, true, by omega, by simp [gap]; omega⟩
    · exact ⟨sp - 56, false, by omega, by simp [gap]; omega⟩
  have step : gap extra ≤ 8 := by cases extra <;> decide
  have room : ¬ n + 40 < 8 * Xeno.subject.stackWords := by omega
  have sys : (n + 40) % 16 = 8 := by omega
  let cont := word (continuation i.bridge k.body)
  let stack := padStack extra pad (bp :: ra :: (args.words ++ tail))
  have inner := leaf {cpu with rax := args.last} cont stack
  unfold runAdapter invoke
  rw [loaded.target, if_neg (fun h => h rfl), pass args n extra aligned pad bp ra cpu tail top]
  simp only [bind, Except.bind, need, push, if_neg (show ¬ n + 48 < 8 by omega)]
  unfold runLeaf
  simp only [show n + 48 - 8 = n + 40 by omega, sys, room, ne_eq, not_true_eq_false,
    or_self, if_false]
  rw [loaded.text]
  apply propagate inner
  · intro trapped
    erw [trapped]
  · intro v ret
    erw [ret]
    have count : n + 40 + 8 * (stack.length + 1) - 8 * stack.length = n + 48 := by omega
    simp only [stack] at count
    simp [observe, resume, need, count, cont, stack]
    have next : n + 56 + gap extra + 8 = n + 64 + gap extra := by omega
    erw [next, leave k n (by omega) extra pad bp ra {cpu with args := args.regs, rax := v}
      (args.words ++ tail)]

-- Before E8 the arguments are already on the stack. ADD must not wrap
-- even if the following PUSH would bring the stack pointer back in range.
structure SiteSafe (sp : Nat) (words tail : List Word) : Prop where
  aligned : sp % 8 = 0
  enough : 8 + bytesBelow ≤ sp
  top : sp + 8 * (words ++ tail).length ≤ 2^64
  cleanup : sp + 8 * words.length < 2^64

def Delivers {k : Kind} (i : Image) (s : Site) (args : Args k) (out : Outcome) : Prop :=
  ∀ sp pad bp (cpu : CPU) tail, SiteSafe sp args.words tail →
    out.holds (runSite i k s pad ⟨sp, bp, {cpu with stack := args.words ++ tail}⟩)
      (.error .trap)
      (fun v => .ok ⟨v, word (s.pc + 13), sp + 8 * args.words.length - 8, bp, v :: tail⟩)

theorem siteCorrect {k : Kind} (i : Image) (loaded : Loaded i k)
    (s : Site) (target : s.target k = some i.bridge) (pc : s.pc + 13 < 2^64)
    (args : Args k) (out : Outcome) (leaf : Leaf args.regs out) :
    Delivers i s args out := by
  intro sp pad bp cpu tail safe
  obtain ⟨align, enough, top, cleanup⟩ := safe
  obtain ⟨n, rfl⟩ : ∃ n, sp = n + 8 := ⟨sp - 8, by omega⟩
  have room : Safe n (word (s.pc + 5) :: (args.words ++ tail)) := by
    constructor
    · omega
    · omega
    · simp only [List.length_cons]
      omega
  have inner := adapterCorrect i loaded args out leaf n pad bp (word (s.pc + 5)) cpu tail room
  unfold runSite invoke
  rw [target, if_neg (fun h => h rfl)]
  simp only [bind, Except.bind, need, pushAt n 8 _ _ _ (by decide), Nat.sub_self, Nat.add_zero]
  apply propagate inner
  · intro trap
    erw [trap]
  · intro v ret
    erw [ret]
    simp only [resume, ne_eq, not_true_eq_false, if_false]
    have collect : runOps pad k.collect ⟨n + 8, bp, {cpu with rax := v, stack := args.words ++ tail}⟩ =
        some ⟨n + 8 + 8 * args.words.length - 8, bp, {cpu with rax := v, stack := v :: tail}⟩ := by
      cases args <;> rfl
    have length : (k.collect.flatMap ABI.Op.bytes).length = 8 := by cases k <;> rfl
    have bound : n + 8 + 8 * args.words.length - 8 + 8 < 2^64 := by omega
    erw [collect]
    simp only [length, if_pos (And.intro pc bound)]
    rfl

end Xeno.LinkCall
