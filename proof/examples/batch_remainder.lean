by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬p := by
    split <;> simp_all
  constructor
  · exact ⟨fun _ => 1, rfl⟩
  · intro a old
    constructor
    · simp [subject, conditions, eval, Op.eval, CC.eval, zero]
      split
      · simp
      · split <;> simp
    · intro pre
      simp [subject, conditions, eval, Op.eval, CC.eval, zero] at pre
      have allowed : 0 ≤ (a .rdi).toInt ∧ 0 < (a .rsi).toInt := by
        split at pre
        · contradiction
        · split at pre
          · contradiction
          · omega
      have nz : (a .rsi).toInt ≠ 0 := by omega
      have safe : (a .rsi).toInt ≠ -1 := by omega
      constructor
      · intro v
        simp [subject, conditions, eval, Op.eval, CC.eval, zero, Division.eval, nz, safe]
        split
        · simp
        · split
          · simp
          · split <;> simp
      · constructor
        · refine ⟨a .rdi, (a .rdi).toInt.toNat, rfl, ?_⟩
          simp [Loop.Visit, Loop.single, update, subject, conditions, eval, Op.eval, CC.eval,
            zero, Division.eval, nz, safe]
          omega
        · intro x n head
          simp [Loop.Visit, Loop.single, update, subject, conditions, eval, Op.eval, CC.eval,
            zero, Division.eval, nz, safe] at head
          have nonneg : 0 ≤ x.toInt := by omega
          have notneg : ¬ x.toInt < 0 := by omega
          simp only [if_neg notneg] at head
          obtain ⟨same, rank⟩ := head
          have preserved :
              (x.toInt.tmod (a .rsi).toInt).bmod 18446744073709551616 =
              ((a .rdi).toInt.tmod (a .rsi).toInt).bmod 18446744073709551616 := by
            split at same
            · assumption
            · contradiction
          simp [Loop.Visit, Loop.single, update, subject, conditions, eval, Op.eval, CC.eval, Bin.math,
            zero, Division.eval, nz, safe]
          split
          · rename_i small
            have exactX : x.toInt.bmod 18446744073709551616 = x.toInt :=
              Int.bmod_eq_self_of_le (BitVec.le_toInt x) BitVec.toInt_lt
            rw [Int.tmod_eq_of_lt nonneg small, exactX] at preserved
            have short : ¬ (a .rsi).toInt ≤ x.toInt := by omega
            simp only [if_neg notneg, if_neg short, if_pos preserved]
          · rename_i enough
            have upper := BitVec.toInt_lt (x := x)
            have room : 0 ≤ x.toInt - (a .rsi).toInt := by omega
            have fits : -2^63 ≤ x.toInt - (a .rsi).toInt ∧
                x.toInt - (a .rsi).toInt < 2^63 := by omega
            have exactY := (signFits _).mpr fits
            have modEq : (x.toInt - (a .rsi).toInt).tmod (a .rsi).toInt =
                x.toInt.tmod (a .rsi).toInt := by
              rw [Int.tmod_eq_emod_of_nonneg room, Int.tmod_eq_emod_of_nonneg nonneg,
                Int.emod_sub_cancel]
            refine ⟨BitVec.ofInt 64 (x.toInt - (a .rsi).toInt), ?_,
              (x.toInt - (a .rsi).toInt).toNat, ?_⟩
            · exact if_pos fits
            · have stays : ¬ x.toInt - (a .rsi).toInt < 0 := by omega
              simp only [exactY, modEq, preserved, if_neg stays, if_true]
              simp
              omega
