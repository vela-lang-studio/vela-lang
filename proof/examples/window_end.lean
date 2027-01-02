by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, Bin.unsigned, UCC.eval, CC.eval, sameBits, zero,
      Shift.eval, Nat.shiftLeft_eq]
    split
    · simp
    have count : (a .rsi).toNat * 2 < 18446744073709551616 := by omega
    have size : (a .rsi).toNat * 2 ≤ 18446744073709551615 := by omega
    have room : 18446744073709551615 - (a .rsi).toNat * 2 < 18446744073709551616 := by omega
    simp [count, Nat.mod_eq_of_lt count, size, Nat.mod_eq_of_lt room, zero]
    split
    · simp
    split
    · simp
    have trim : (a .rdx).toNat ≤ (a .rdi).toNat := by omega
    have first : (a .rdi).toNat + (a .rsi).toNat * 2 < 18446744073709551616 := by omega
    have last : (a .rdx).toNat ≤ (a .rdi).toNat + (a .rsi).toNat * 2 := by omega
    have diff : (a .rdi).toNat - (a .rdx).toNat < 18446744073709551616 := by omega
    have post : (a .rdi).toNat - (a .rdx).toNat + (a .rsi).toNat * 2 < 18446744073709551616 := by omega
    have equal : (a .rdi).toNat + (a .rsi).toNat * 2 - (a .rdx).toNat =
        (a .rdi).toNat - (a .rdx).toNat + (a .rsi).toNat * 2 := by omega
    simp [first, last, trim, post, Nat.mod_eq_of_lt first, Nat.mod_eq_of_lt diff, equal, zero]
    intro v
    split <;> simp
