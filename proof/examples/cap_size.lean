by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  have capped (a : Inputs) (v : Word) :
      conditions a v subject.post =
      some (decide (v.toNat = min (a .rdi).toNat (a .rsi).toNat)) := by
    simp [subject, conditions, eval, Op.eval, UCC.eval, CC.eval, sameBits, zero]
    rcases Nat.lt_or_ge (a .rdi).toNat (a .rsi).toNat with less | more
    · have neg : ¬ (a .rsi).toNat ≤ (a .rdi).toNat := by omega
      simp [neg, less, zero]
      split
      · simp
        omega
      split <;> simp_all <;> omega
    · have neg : ¬ (a .rdi).toNat < (a .rsi).toNat := by omega
      simp [more, neg, zero]
      split
      · simp
        omega
      split <;> simp_all <;> omega
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [capped]
    simp [subject, conditions, eval, Op.eval, UCC.eval, zero]
    split <;> simp <;> omega
