by
  have branch {α : Type} (p : Prop) [Decidable p] (x y : α) :
      (if p then some x else some y) = some (if p then x else y) := by split <;> rfl
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by split <;> simp_all
  have nonzero (p : Prop) [Decidable p] :
      (if p then 0#64 else 1#64).toInt = 0 ↔ p := by split <;> simp_all
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval, zero, nonzero, branch]
    rcases Classical.em ((a .rdi).toInt = 0) with free | taken
    · rcases Classical.em ((a .rdx).toInt = 0) with copy | keep <;> simp_all
    · rcases Classical.em (0 ≤ (a .rdi).toInt) with shared | writer
      · rcases Classical.em ((a .rsi).toInt = 0) with read | write <;> simp_all
      · simp [taken, writer]
