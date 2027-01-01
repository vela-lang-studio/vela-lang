by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  have range (a : Inputs) (old limit : Word) :
      conditions a old [.bin (.cmp .le) (.lit 0) (.arg .rdi),
        .bin (.cmp .le) (.arg .rdi) (.lit 65535),
        .bin (.cmp .le) (.lit 0) (.arg .rsi),
        .bin (.cmp .le) (.arg .rsi) (.lit limit)] =
      some (decide (0 ≤ (a .rdi).toInt ∧ (a .rdi).toInt ≤ 65535 ∧
                    0 ≤ (a .rsi).toInt ∧ (a .rsi).toInt ≤ limit.toInt)) := by
    simp [conditions, eval, Op.eval, CC.eval, zero]
    split <;> simp_all
    · omega
    split <;> simp_all
    · omega
    split <;> simp_all
    · omega
    split <;> simp_all <;> omega
  constructor
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      rw [show conditions a old subject.helper.pre = _ from range a old 1024]
      simp
      intro lo hi minHeader maxHeader
      have fits : -2^63 ≤ (a .rdi).toInt + (a .rsi).toInt ∧
          (a .rdi).toInt + (a .rsi).toInt < 2^63 := by omega
      simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval]
      simp only [checked, if_pos fits, Option.bind]
      simp [zero]
      intro v
      split <;> simp
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      rw [show conditions a old subject.pre = _ from range a old 1020]
      simp
      intro lo hi minOptions maxOptions
      have add : -2^63 ≤ (a .rsi).toInt + 4 ∧ (a .rsi).toInt + 4 < 2^63 := by omega
      have header := (signFits _).mpr add
      have size : -2^63 ≤ (a .rdi).toInt + ((a .rsi).toInt + 4) ∧
          (a .rdi).toInt + ((a .rsi).toInt + 4) < 2^63 := by omega
      have packet := (signFits _).mpr size
      have fits : -2^63 ≤ (a .rdi).toInt + ((a .rsi).toInt + 4) + ((a .rsi).toInt + 4) ∧
          (a .rdi).toInt + ((a .rsi).toInt + 4) + ((a .rsi).toInt + 4) < 2^63 := by omega
      have framed (w : Word) : conditions a w subject.post = some (decide
          (w.toInt = (a .rdi).toInt + ((a .rsi).toInt + 4) + ((a .rsi).toInt + 4))) := by
        simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval]
        simp only [checked, if_pos add, Option.bind, header, if_pos size, packet, if_pos fits,
          (signFits _).mpr fits]
        simp [zero]
        split <;> simp_all
      constructor
      · intro w
        simp [framed]
      · simp [prologue, Calls.Prefix.evaluate, Calls.Prefix.runFrom, Calls.Action.effect,
          conditions, eval, Op.eval, Bin.math, CC.eval, update]
        have bound : (a .rsi).toInt + 4 ≤ 1024 := by omega
        simp only [checked, if_pos add, Option.map, Option.bind, update, if_true, header, if_pos bound]
        simp
        refine ⟨[a .rdi, BitVec.ofInt 64 ((a .rsi).toInt + 4)], rfl, ?_, ?_⟩
        · rw [show ∀ b, conditions b old subject.helper.pre = _ from fun b => range b old 1024]
          simp only [Calls.assign, Calls.registers, Calls.write, header]
          simp [lo, hi, bound]
          omega
        · intro v post
          simp [subject, conditions, eval, Op.eval, Bin.math, CC.eval, Calls.assign,
            Calls.registers, Calls.write, header] at post
          simp only [checked, header, if_pos size, Option.bind, packet] at post
          simp [zero] at post
          refine ⟨BitVec.ofInt 64 (v.toInt + ((a .rsi).toInt + 4)), ?_, ?_⟩
          · simp [continuation, eval, Op.eval, Bin.math, update, header]
            simp only [header, post, checked, if_pos fits]
          · rw [framed, post, (signFits _).mpr fits]
            simp
