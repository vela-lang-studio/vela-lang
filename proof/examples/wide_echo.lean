by
  have twice (k : Narrow) (x : Word) : k.low (k.low x) = k.low x :=
    (k.inRange _).mpr (k.range x)
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      simp [subject, conditions, eval, Op.eval, Unary.eval, CC.eval, zero, twice]
      intro v
      split <;> simp
  · constructor
    · exact ⟨fun _ => 0, rfl⟩
    · intro a old
      simp [subject, continuation, conditions, eval, Op.eval, Unary.eval, CC.eval, zero,
        Narrow.widen, Calls.evaluate, Calls.assign, Calls.registers, Calls.write, update, twice]
      intro v
      split <;> simp
