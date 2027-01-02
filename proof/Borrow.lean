import Std

namespace Borrow

-- Both stacks are newest first. A root identifies a binding, including all its fields.
structure Loan where
  root : Nat
  exclusive : Bool
  stamp : Nat

def conflicts (q : Loan) (stack : List Loan) : Bool :=
  stack.any fun a => a.root == q.root && (q.exclusive || a.exclusive)

def Compatible : List Loan → Prop
  | [] => True
  | a :: rest => Compatible rest ∧ conflicts a rest = false

-- The signed slot stores a positive temporary number, negated for a writer.
def code (a : Loan) : Int :=
  let n : Int := a.stamp + 1
  if a.exclusive then -n else n

def slot (root : Nat) : List Loan → Int
  | [] => 0
  | a :: rest => if a.root = root then code a else slot root rest

def blocked (q : Loan) (value : Int) : Bool :=
  decide (value < 0) || (value != 0 && q.exclusive)

def hold (a : Loan) (stack : List Loan) : List Loan :=
  if slot a.root stack = 0 then a :: stack else stack

def compact : List Loan → List Loan
  | [] => []
  | a :: rest => hold a (compact rest)

private theorem slotHold (root : Nat) (a : Loan) (stack : List Loan) :
    slot root (hold a stack) =
      if a.root = root ∧ slot root stack = 0 then code a else slot root stack := by
  by_cases h : a.root = root <;> simp [hold, slot, h] <;> split <;> simp_all [slot]

private theorem sameRoot (q a : Loan) (v : Int) (ok : blocked a v = false) :
    blocked q (if v = 0 then code a else v) =
      ((q.exclusive || a.exclusive) || blocked q v) := by
  by_cases zero : v = 0
  · have nonneg : ¬ (a.stamp : Int) + 1 < 0 := by omega
    have nonzero : (a.stamp : Int) + 1 ≠ 0 := by omega
    cases h : a.exclusive <;>
      simp [zero, blocked, code, h, nonneg, nonzero]
  · have shared : a.exclusive = false := by
      simp [blocked, zero] at ok
      exact ok.2
    cases h : q.exclusive <;> simp [blocked, shared, zero, h]

theorem conflictsAgree (q : Loan) (stack : List Loan) (ok : Compatible stack) :
    blocked q (slot q.root (compact stack)) = conflicts q stack := by
  induction stack generalizing q with
  | nil => rfl
  | cons a rest ih =>
    obtain ⟨tail, allowed⟩ := ok
    have current : conflicts q (a :: rest) =
        ((a.root == q.root && (q.exclusive || a.exclusive)) || conflicts q rest) := by
      simp [conflicts]
    rw [compact, slotHold, current, ← ih q tail]
    by_cases eq : a.root = q.root
    · have okSlot := (ih a tail).trans allowed
      rw [eq] at okSlot
      simpa [eq] using sameRoot q a _ okSlot
    · simp [eq]

-- The counter advances by one word of type bits. The guard is checked
-- before incrementing and earlier type bits cannot reach the next base.
theorem temporaryOrder (n oldTy ty : Nat)
    (guard : n * 0x100000000 < 0x7fffffff00000000)
    (oldFits : oldTy < 0x100000000) (fits : ty < 0x100000000) :
    let first := (n + 1) * 0x100000000
    let fresh := first + ty
    n * 0x100000000 + oldTy < first ∧ first ≤ fresh ∧
      0 < fresh ∧ fresh ≤ 0x7fffffffffffffff := by
  dsimp
  omega

-- Stop at the first older entry in the chain of occupied slots.
def release (first : Int) : List Loan → List Loan
  | [] => []
  | a :: rest =>
    if -first < code a ∧ code a < first then a :: rest else release first rest

-- Truncating the reference stack discards the prefix acquired in this scope.
-- Repeated shared loans of an outer root need no slot of their own.
theorem releaseRestores (prior recent : List Loan) (first : Int)
    (older : ∀ a ∈ prior, (a.stamp : Int) + 1 < first)
    (newer : ∀ a ∈ recent, first ≤ (a.stamp : Int) + 1) :
    release first (compact (recent ++ prior)) = compact prior := by
  induction recent with
  | nil =>
    rw [List.nil_append]
    induction prior with
    | nil => rfl
    | cons a rest ih =>
      have before := older a (by simp)
      have keep : -first < code a ∧ code a < first := by
        simp only [code]
        split <;> omega
      rw [compact, hold]
      split
      · simp [release, keep]
      · exact ih (fun x hx => older x (by simp [hx]))
  | cons a rest ih =>
    have after := newer a (by simp)
    have pop : ¬ (-first < code a ∧ code a < first) := by
      simp only [code]
      split <;> omega
    have tail := ih (fun x hx => newer x (by simp [hx]))
    rw [List.cons_append, compact, hold]
    split
    · simpa [release, pop] using tail
    · exact tail

-- For each owner, "moved" is possible and "written" must be definite.
-- An arm that returned contributes no path at the join.
structure Path where
  moved : Bool
  written : Bool

def join : Option Path → Option Path → Option Path
  | none, other => other
  | some yes, none => some yes
  | some yes, some no => some ⟨yes.moved || no.moved, yes.written && no.written⟩

def Covers : Option Path → Option Path → Prop
  | _, none => True
  | none, some _ => False
  | some upper, some actual =>
    (actual.moved = true → upper.moved = true) ∧ (upper.written = true → actual.written = true)

theorem joinExact (upper yes no : Option Path) :
    Covers upper (join yes no) ↔ Covers upper yes ∧ Covers upper no := by
  cases upper <;> cases yes <;> cases no <;>
    simp [Covers, join, or_imp, forall_and, and_assoc, and_comm, and_left_comm]

-- Project execution onto one owner. A move also needs a live input.
inductive Action where
  | read | move | write

def needsInput : List Action → Bool
  | [] | .write :: _ => false
  | _ => true

-- A missing result is a use after move. A false result leaves the binding moved.
def run (live : Bool) : List Action → Option Bool
  | [] => some live
  | .write :: rest => run true rest
  | .read :: rest => if live then run true rest else none
  | .move :: rest => if live then run false rest else none

def iterations (exit : List Action) : List (List Action) → Bool → Option Bool
  | [], live => run live exit
  | t :: rest, live => (run live t).bind (iterations exit rest)

private theorem readNeedsLive (live : Bool) (t : List Action)
    (ok : run live t ≠ none) (reads : needsInput t = true) : live = true := by
  cases t with
  | nil => contradiction
  | cons a rest => cases a <;> cases live <;> simp_all [run, needsInput]

-- Each back edge contains a condition and a continuing body. The exit includes
-- the last condition and may instead end in a return from the body.
theorem loopSafe (entry : Bool) (backs : List (List Action)) (exit : List Action)
    (checked : ∀ t ∈ exit :: backs, run entry t ≠ none)
    (guard : (∃ t ∈ exit :: backs, needsInput t = true) →
      ∀ t ∈ backs, run entry t = some true) :
    iterations exit backs entry ≠ none := by
  by_cases reads : ∃ t ∈ exit :: backs, needsInput t = true
  · have stable := guard reads
    obtain ⟨t, mem, used⟩ := reads
    have live := readNeedsLive entry t (checked t mem) used
    have last := checked exit (by simp)
    clear guard mem checked
    subst entry
    induction backs with
    | nil => exact last
    | cons a rest ih =>
      rw [iterations, stable a (by simp)]
      exact ih (fun t ht => stable t (by simp [ht]))
  · have valid (t) (mem : t ∈ exit :: backs) (live : Bool) : run live t ≠ none := by
      have first : needsInput t ≠ true := fun h => reads ⟨t, mem, h⟩
      have ok := checked t mem
      cases t with
      | nil => simp [run]
      | cons a rest => cases a <;> simp [run, needsInput] at first ok ⊢ <;> assumption
    clear guard checked reads
    induction backs generalizing entry with
    | nil => exact valid exit (by simp) entry
    | cons a rest ih =>
      rw [iterations]
      cases h : run entry a with
      | none => exact (valid a (by simp) entry h).elim
      | some next =>
        apply ih next
        intro t ht
        apply valid t
        simp only [List.mem_cons] at ht ⊢
        exact ht.imp_right Or.inr

end Borrow
