by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, zero]
      split <;> simp
      split <;> simp_all
      · intro ok
        omega
      have hi := BitVec.toInt_lt (x := a .rdi)
      have fits : -2^63 ≤ (a .rdi).toInt - (a .rsi).toInt ∧
          (a .rdi).toInt - (a .rsi).toInt < 2^63 := by omega
      simp only [checked, if_pos fits, Option.bind]
      simp [zero]
      intro v
      split <;> simp
  · constructor
    · exact ⟨fun r => match r with | .rsi => 1 | _ => 0, rfl⟩
    · intro a old
      simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, zero]
      split <;> simp
      split <;> simp_all
      · intro ok
        omega
      have hi := BitVec.toInt_lt (x := a .rsi)
      have inc : -2^63 ≤ (a .rdi).toInt + 1 ∧ (a .rdi).toInt + 1 < 2^63 := by omega
      have room : -2^63 ≤ (a .rsi).toInt - ((a .rdi).toInt + 1) ∧
          (a .rsi).toInt - ((a .rdi).toInt + 1) < 2^63 := by omega
      have exactInc := (signFits _).mpr inc
      constructor
      · intro v
        simp only [checked, if_pos inc, Option.bind, exactInc, if_pos room]
        split <;> simp
      · refine ⟨[a .rsi, BitVec.ofInt 64 ((a .rdi).toInt + 1)], ?_, ?_, ?_⟩
        · simp [Calls.evaluate, eval, Op.eval, Bin.math]
          simp only [checked, if_pos inc, Option.bind]
        · simp only [Calls.assign, Calls.write, Calls.registers, exactInc]
          split <;> simp <;> omega
        · intro v post
          simp only [Calls.assign, Calls.write, Calls.registers, checked, if_pos inc,
            Option.bind, exactInc] at post ⊢
          exact post
