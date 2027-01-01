by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  have entry (a : Inputs) (old : Word) :
      conditions a old subject.pre =
      some (decide (0 ≤ (a .rdi).toInt ∧ 0 ≤ (a .rsi).toInt)) := by
    simp [subject, conditions, eval, Op.eval, CC.eval, zero]
    split <;> simp_all
    · omega
    split <;> simp_all <;> omega
  have grant (a : Inputs) (v : Word) :
      conditions a v subject.helper.post =
      some (decide (v.toInt = min (a .rdi).toInt (a .rsi).toInt)) := by
    have order : (a .rdi).toInt < (a .rsi).toInt ∨ (a .rsi).toInt ≤ (a .rdi).toInt := by omega
    rcases order with less | more
    · have neg : ¬ (a .rsi).toInt ≤ (a .rdi).toInt := by omega
      simp [subject, conditions, eval, Op.eval, CC.eval, zero, less, neg]
      split <;> simp_all <;> omega
    · have neg : ¬ (a .rdi).toInt < (a .rsi).toInt := by omega
      simp [subject, conditions, eval, Op.eval, CC.eval, zero, more, neg]
      split <;> simp_all <;> omega
  constructor
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      rw [show subject.helper.pre = subject.pre from rfl, entry]
      simp [grant]
      intro x y
      simp [subject, eval, Op.eval, CC.eval, zero]
      split <;> simp <;> omega
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      rw [entry]
      simp
      intro available requested
      have hi := BitVec.toInt_lt (x := a .rdi)
      have rem (w : Word) : conditions a w subject.post = some (decide
          (w.toInt = (a .rdi).toInt - min (a .rsi).toInt (a .rdi).toInt)) := by
        have order : (a .rsi).toInt < (a .rdi).toInt ∨ (a .rdi).toInt ≤ (a .rsi).toInt := by omega
        rcases order with less | more
        · have neg : ¬ (a .rdi).toInt ≤ (a .rsi).toInt := by omega
          have fits : -2^63 ≤ (a .rdi).toInt - (a .rsi).toInt ∧
              (a .rdi).toInt - (a .rsi).toInt < 2^63 := by omega
          simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, zero, less, neg]
          have exactSub := (signFits _).mpr fits
          simp only [checked, if_pos fits, Option.bind, exactSub]
          split <;> simp_all <;> omega
        · have neg : ¬ (a .rsi).toInt < (a .rdi).toInt := by omega
          simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, zero, more, neg]
          split <;> simp_all <;> omega
      constructor
      · intro v
        rw [rem]
        simp
      · refine ⟨[a .rsi, a .rdi], rfl, ?_, ?_⟩
        · rw [show subject.helper.pre = subject.pre from rfl, entry]
          simp [Calls.assign, Calls.registers, Calls.write, available, requested]
        · intro v post
          rw [grant] at post
          simp [Calls.assign, Calls.registers, Calls.write] at post
          have fits : -2^63 ≤ (a .rdi).toInt - v.toInt ∧
              (a .rdi).toInt - v.toInt < 2^63 := by omega
          refine ⟨BitVec.ofInt 64 ((a .rdi).toInt - v.toInt), ?_, ?_⟩
          · simp [continuation, eval, Op.eval, Bin.math, update]
            exact if_pos fits
          · rw [rem, (signFits _).mpr fits, post]
            simp
