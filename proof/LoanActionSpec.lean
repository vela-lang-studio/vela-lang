namespace Xeno

theorem loanResult (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word) :
    ∃ v, execute text {initial with args := a, stack := ra :: stack, skip := 0} =
          .returned v ra stack ∧
      v.toInt = if (a .rdi).toInt < 0 ∨ ((a .rdi).toInt ≠ 0 ∧ (a .rsi).toInt ≠ 0) then -1
        else if (a .rdi).toInt = 0 ∧ (a .rdx).toInt ≠ 0 then 1 else 0 := by
  obtain ⟨v, body, post⟩ := ((object_correct.2.1.2 a initial.r10).2 rfl).2
  refine ⟨v, ?_, ?_⟩
  · rw [object_correct.1.2.2]
    have ready : conditions a initial.r10 subject.pre = some true := rfl
    simp only [meaning, ready, if_true, body, post, observation]
  · have branch (p : Prop) [Decidable p] (x y : Word) :
        (if p then some x else some y) = some (if p then x else y) := by split <;> rfl
    by_cases free : (a .rdi).toInt = 0
    · by_cases copy : (a .rdx).toInt = 0 <;>
        simp [subject, eval, Op.eval, CC.eval, free, copy, branch] at body <;>
        subst v <;> simp [free, copy]
    · by_cases writer : (a .rdi).toInt < 0
      · have neg : ¬ 0 ≤ (a .rdi).toInt := by omega
        simp [subject, eval, Op.eval, CC.eval, free, neg, branch] at body
        subst v
        simp [writer]
      · have shared : 0 ≤ (a .rdi).toInt := by omega
        by_cases read : (a .rsi).toInt = 0 <;>
          simp [subject, eval, Op.eval, CC.eval, free, shared, read, branch] at body <;>
          subst v <;> simp [writer, free, read]

end Xeno

namespace Borrow

private theorem slotFree (root : Nat) (stack : List Loan) :
    slot root (compact stack) = 0 ↔ ∀ a ∈ stack, a.root ≠ root := by
  induction stack with
  | nil => simp [compact, slot]
  | cons a rest ih =>
    have used : code a ≠ 0 := by
      simp only [code]
      split <;> omega
    rw [compact, slotHold, List.forall_mem_cons, ← ih]
    by_cases matchRoot : a.root = root
    · by_cases empty : slot root (compact rest) = 0 <;> simp [matchRoot, empty, used]
    · simp [matchRoot]

-- The caller provides the compact slot and encodes an exclusive request
-- as a nonzero integer. A zero hold denotes a check without registration.
theorem loanDecision (q : Loan) (loans : List Loan) (ok : Compatible loans)
    (a : Xeno.Inputs) (initial : Xeno.CPU) (ra : Xeno.Word) (stack : List Xeno.Word)
    (slotInput : (a .rdi).toInt = slot q.root (compact loans))
    (request : (a .rsi).toInt ≠ 0 ↔ q.exclusive = true) :
    ∃ v, Xeno.execute Xeno.text {initial with args := a, stack := ra :: stack, skip := 0} =
          .returned v ra stack ∧
      (v.toInt = -1 ↔ conflicts q loans = true) ∧
      (v.toInt = 1 ↔ (a .rdx).toInt ≠ 0 ∧ ∀ prior ∈ loans, prior.root ≠ q.root) ∧
      (v.toInt = 0 ∨ v.toInt = 1 ∨ v.toInt = -1) := by
  obtain ⟨v, returned, action⟩ := Xeno.loanResult a initial ra stack
  refine ⟨v, returned, ?_⟩
  rw [action, ← conflictsAgree q loans ok, ← slotFree, ← slotInput]
  simp only [blocked, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, bne_iff_ne, ← request]
  split
  · simp <;> omega
  · split <;> simp <;> omega

end Borrow

#print axioms Xeno.loanResult
#print axioms Borrow.loanDecision
