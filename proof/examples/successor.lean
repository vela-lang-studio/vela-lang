by
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval]
    constructor
    · split <;> simp
    · intro pre
      constructor
      · intro v
        split <;> simp
      · have lo := BitVec.le_toInt (a .rdi)
        have hi : (a .rdi).toInt < 9223372036854775807 := by
          split at pre
          · assumption
          · simp at pre
        have fits : -2^63 ≤ (a .rdi).toInt + 1 ∧ (a .rdi).toInt + 1 < 2^63 := by omega
        have exactResult := (signFits _).mpr fits
        refine ⟨BitVec.ofInt 64 ((a .rdi).toInt + 1), ?_, ?_⟩
        · simp only [Bin.math, checked, if_pos fits]
        · rw [exactResult]
          have up : (a .rdi).toInt < (a .rdi).toInt + 1 := by omega
          simp [up]
