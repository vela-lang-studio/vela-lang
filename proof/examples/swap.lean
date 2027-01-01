by
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, update, Op.eval, CC.eval]
    intro v
    split <;> simp
