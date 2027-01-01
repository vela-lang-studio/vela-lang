by
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval]
    constructor
    · intro v
      split <;> simp
      split <;> simp
      split
      · rename_i impossible
        split at impossible <;> contradiction
      · split <;> simp
    · split <;> simp
      · split <;> simp <;> omega
      · split <;> simp <;> omega
