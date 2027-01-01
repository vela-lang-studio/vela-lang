by
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, update, Op.eval, CC.eval, Bin.math]
    constructor
    · split <;> simp
    · intro pre
      have lo := BitVec.le_toInt (a .rdi)
      have hi := BitVec.toInt_lt (x := a .rdi)
      have safe : (a .rdi).toInt ≠ -9223372036854775808 := by
        split at pre
        · simp at pre
        · assumption
      have fits : -2^63 ≤ -(a .rdi).toInt ∧ -(a .rdi).toInt < 2^63 := by omega
      have checkedNeg : checked (-(a .rdi).toInt) = some (BitVec.ofInt 64 (-(a .rdi).toInt)) := by
        simp only [checked, if_pos fits]
      have exactNeg := (signFits _).mpr fits
      simp only [checkedNeg, Option.bind, exactNeg]
      constructor
      · intro v
        have eq : v.toInt = (a .rdi).toInt ∨ v.toInt ≠ (a .rdi).toInt := by omega
        rcases eq with same | other
        · simp [same]
          split <;> simp
        · simp [other]
          split <;> simp
          split <;> simp
      · have sign : (a .rdi).toInt < 0 ∨ 0 ≤ (a .rdi).toInt := by omega
        rcases sign with neg | pos
        · have nonnegative : 0 ≤ -(a .rdi).toInt := by omega
          have different : -(a .rdi).toInt ≠ (a .rdi).toInt := by omega
          simp [neg, update, exactNeg, nonnegative, different]
        · have notNeg : ¬ (a .rdi).toInt < 0 := by omega
          simp [notNeg, update, pos]
