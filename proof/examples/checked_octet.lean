by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  have fits (x : Nat) : x % 256 % 18446744073709551616 < 65536 := by omega
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval, UCC.eval, sameBits, Unary.eval,
      Format.cast, Format.limit, Format.signed, Format.bits, Narrow.signed, Narrow.bits, Narrow.low, zero, fits]
    constructor
    · split <;> simp
    · intro bound
      constructor
      · intro v
        split <;> simp
      · refine ⟨Narrow.u16.low (a .rdi), ?_⟩
        simp [Narrow.low, Narrow.signed, Narrow.bits]
        omega
