namespace Xeno

-- Interpret the three signed argument registers in mathematical integers.
theorem regionResult (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word) :
    ∃ v, execute text {initial with args := a, stack := ra :: stack, skip := 0} =
      .returned v ra stack ∧
      v.toInt = if 0 ≤ (a .rsi).toInt ∧ 0 ≤ (a .rdx).toInt ∧
          (a .rsi).toInt + (a .rdx).toInt ≤ (a .rdi).toInt
        then (a .rsi).toInt + (a .rdx).toInt else -1 := by
  obtain ⟨v, returned, post⟩ := object_correct.2.2 a initial ra stack rfl
  refine ⟨v, returned, ?_⟩
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by split <;> simp_all
  simp [subject, conditions, eval, Op.eval, CC.eval, Bin.math, zero] at post
  by_cases bad : v.toInt = -1
  · split
    · rename_i valid
      have lo : ¬ (a .rsi).toInt < 0 := by omega
      have hi : ¬ (a .rdi).toInt < (a .rsi).toInt := by omega
      have size : ¬ (a .rdx).toInt < 0 := by omega
      have upper := BitVec.toInt_lt (x := a .rdi)
      have fits : -2^63 ≤ (a .rdi).toInt - (a .rsi).toInt ∧
          (a .rdi).toInt - (a .rsi).toInt < 2^63 := by omega
      have room : ¬ (a .rdi).toInt - (a .rsi).toInt < (a .rdx).toInt := by omega
      simp only [checked, if_pos fits] at post
      simp [lo, hi, size, bad, zero, (signFits _).mpr fits, room] at post
    · exact bad
  · have lo : ¬ (a .rsi).toInt < 0 := by
      intro neg
      simp [bad, neg] at post
    have hi : (a .rsi).toInt ≤ v.toInt := by
      apply Classical.byContradiction
      intro large
      simp [bad, lo, large] at post
    have inside : v.toInt ≤ (a .rdi).toInt := by
      apply Classical.byContradiction
      intro past
      simp [bad, lo, hi, past] at post
    have upper := BitVec.toInt_lt (x := v)
    have fits : -2^63 ≤ v.toInt - (a .rsi).toInt ∧ v.toInt - (a .rsi).toInt < 2^63 := by omega
    simp only [checked, if_pos fits] at post
    simp [bad, lo, hi, inside, zero, (signFits _).mpr fits] at post
    split <;> omega

end Xeno

#print axioms Xeno.regionResult
