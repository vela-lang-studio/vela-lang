-- Append this theorem to the quota_grant replay built with its hand proof.
open Vela
set_option maxRecDepth 8192 in
theorem quotaBound (a : Inputs) (s : CPU) (ra : Word) (stack : List Word)
    (pre : conditions a s.r10 subject.pre = some true) :
    ∃ v steps, Loop.countObject subject text {s with args := a, stack := ra :: stack, skip := 0}
        ((a .rdi).toInt.toNat + 1) = (some (.returned v ra stack), steps) ∧
      steps ≤ 208 + 125 * (a .rdi).toInt.toNat ∧ conditions a v subject.post = some true := by
  obtain ⟨x, rank, v, steps, init, visit, done, bound, post⟩ :=
    Loop.returnWithCount object_correct a s ra stack pre
  obtain ⟨granted, pending⟩ := x
  simp [subject, eval] at init
  obtain ⟨_, rest⟩ := init
  have measure := visit.2
  simp [subject, Loop.single, update, eval] at measure
  have start : (a .rdi).toInt.toNat = rank := by simp [rest, measure]
  rw [start]
  refine ⟨v, steps, done, ?_, post⟩
  have sizes : (Loop.compile subject).entry.length = 28 ∧
      (Loop.compile subject).cycle.length = 124 ∧ (Loop.compile subject).exit.length = 55 := by decide
  rw [Loop.Code.stepBound, sizes.1, sizes.2.1, sizes.2.2] at bound
  omega
#print axioms quotaBound
