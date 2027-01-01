by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    have hi := BitVec.toInt_lt (x := a .rsi)
    have lo := BitVec.le_toInt (a .rdi)
    have room (nn : 0 ≤ (a .rsi).toInt) :
        -2^63 ≤ 9223372036854775807 - (a .rsi).toInt ∧
        9223372036854775807 - (a .rsi).toInt < 2^63 := by omega
    have req : conditions a old subject.pre = some (decide
        (0 ≤ (a .rsi).toInt ∧ (a .rdi).toInt ≤ 9223372036854775807 - (a .rsi).toInt)) := by
      simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, zero]
      split
      · rename_i neg
        have bad : ¬ 0 ≤ (a .rsi).toInt := by omega
        simp [bad]
      · have nn : 0 ≤ (a .rsi).toInt := by omega
        have fits := room nn
        have exactRoom := (signFits _).mpr fits
        simp only [checked, if_pos fits, Option.bind, exactRoom]
        split <;> simp_all
    rw [req]
    constructor
    · simp
    · intro pre
      simp at pre
      have sumFits : -2^63 ≤ (a .rdi).toInt + (a .rsi).toInt ∧
          (a .rdi).toInt + (a .rsi).toInt < 2^63 := by omega
      have sum : checked ((a .rdi).toInt + (a .rsi).toInt) =
          some (BitVec.ofInt 64 ((a .rdi).toInt + (a .rsi).toInt)) := if_pos sumFits
      constructor
      · intro v
        simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, zero, sum]
        split <;> simp
      · have head (used left : Word) (n : Nat) :
            Loop.Visit subject a old (used, left) n ↔
            0 ≤ used.toInt ∧ used.toInt ≤ (a .rsi).toInt ∧
              left.toInt = (a .rsi).toInt - used.toInt ∧ left.toInt = (n : Int) := by
          simp [Loop.Visit, Loop.single, update, subject, conditions, eval, Op.eval,
            Bin.math, CC.eval, zero]
          have signs : used.toInt < 0 ∨ 0 ≤ used.toInt := by omega
          rcases signs with neg | good
          · have bad : ¬ 0 ≤ used.toInt := by omega
            simp [neg, bad]
          · have nn : ¬ used.toInt < 0 := by omega
            have sizes : used.toInt ≤ (a .rsi).toInt ∨ ¬ used.toInt ≤ (a .rsi).toInt := by omega
            rcases sizes with le | big
            · have fits : -2^63 ≤ (a .rsi).toInt - used.toInt ∧
                  (a .rsi).toInt - used.toInt < 2^63 := by omega
              have exactValue := (signFits _).mpr fits
              simp only [if_neg nn, if_pos le, checked, if_pos fits, Option.bind, exactValue]
              simp [good, le, zero]
            · simp [nn, big]
        constructor
        · refine ⟨((0 : Word), a .rsi), (a .rsi).toInt.toNat, ?_, (head _ _ _).mpr ?_⟩
          · have fits : -2^63 ≤ (a .rsi).toInt ∧ (a .rsi).toInt < 2^63 := by omega
            have same : checked (a .rsi).toInt = some (a .rsi) := by
              rw [checked, if_pos fits, BitVec.ofInt_toInt]
            simp [subject, Loop.single, update, eval, Op.eval, Bin.math, same]
          · simp
            omega
        · intro state rank valid
          obtain ⟨used, left⟩ := state
          obtain ⟨lower, upper, distance, measure⟩ := (head used left rank).mp valid
          simp [subject, Loop.single, update, eval, Op.eval, Bin.math, CC.eval, zero]
          split
          · have done : used.toInt = (a .rsi).toInt := by omega
            refine ⟨BitVec.ofInt 64 ((a .rdi).toInt + (a .rsi).toInt), ?_, ?_⟩
            · rw [done, sum]
            · simp [conditions, eval, Op.eval, Bin.math, sum, CC.eval]
          · have incOK : -2^63 ≤ used.toInt + 1 ∧ used.toInt + 1 < 2^63 := by omega
            have remOK : -2^63 ≤ (a .rsi).toInt - (used.toInt + 1) ∧
                (a .rsi).toInt - (used.toInt + 1) < 2^63 := by omega
            have inc := (signFits _).mpr incOK
            have rest := (signFits _).mpr remOK
            refine ⟨BitVec.ofInt 64 (used.toInt + 1),
              BitVec.ofInt 64 ((a .rsi).toInt - (used.toInt + 1)), ?_,
              rank - 1, (head _ _ _).mpr ?_, by omega⟩
            · simp only [checked, if_pos incOK, Option.bind, inc, if_pos remOK]
            · rw [inc, rest]
              omega
