by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by split <;> simp_all
  have within (x : Int) (bounds : -2^63 ≤ x ∧ x < 2^63) :
      ∃ w, checked x = some w ∧ w.toInt = x :=
    ⟨BitVec.ofInt 64 x, if_pos bounds, (signFits x).mpr bounds⟩
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval, Bin.math, zero]
    rcases Classical.em ((a .rdi).toInt < 0) with neg | pos
    · have encoded : ¬ 0 ≤ (a .rdi).toInt := by omega
      rcases Classical.em ((a .rsi).toInt < 0) with bad | base
      · simp [neg, bad]
      have lo := BitVec.le_toInt (a .rdi)
      have hi := BitVec.toInt_lt (x := a .rsi)
      obtain ⟨off, offset, exactOff⟩ := within (-1 - (a .rdi).toInt) (by omega)
      obtain ⟨len, room, exactLen⟩ := within (9223372036854775807 - (a .rsi).toInt) (by omega)
      rcases Classical.em (off.toInt ≤ len.toInt) with fits | excess
      · obtain ⟨v, total, exactSum⟩ := within ((a .rsi).toInt + off.toInt) (by omega)
        simp [neg, encoded, base, offset, room, fits, total]
        intro result
        split <;> simp
      · simp [neg, base, offset, room, excess]
    · have direct : 0 ≤ (a .rdi).toInt := by omega
      simp [pos, direct]
      intro result
      split <;> simp
