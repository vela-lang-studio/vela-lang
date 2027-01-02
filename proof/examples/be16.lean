by
  have byte (x : Word) :
      (Narrow.u8.low x).toNat = x.toNat % 256 := by
    simp [Narrow.low, Narrow.signed, Narrow.bits, BitVec.toNat_ofNat]
    omega
  have word (x : Word) :
      (Narrow.u16.low x).toNat = x.toNat % 65536 := by
    simp [Narrow.low, Narrow.signed, Narrow.bits, BitVec.toNat_ofNat]
    omega
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  have wide (x : Word) :
      Format.cast (.narrow .u8) (.narrow .u16) (Narrow.u8.low x) = some (Narrow.u8.low x) := by
    simp [Format.cast, Format.limit, Format.signed, Format.bits,
      Narrow.signed, Narrow.bits, byte]
    omega
  have mask : Format.cast .i64 (.narrow .u16) 255#64 = some 255#64 := by decide
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    have post (v : Word) : conditions a v subject.post =
        some (decide ((v.toNat % 65536) / 256 = (a .rdi).toNat % 256 ∧
          v.toNat % 256 = (a .rsi).toNat % 256)) := by
      have low (q : Nat) : q &&& 255 = q % 256 := Nat.and_two_pow_sub_one_eq_mod q 8
      simp [subject, conditions, eval, Option.bind, Op.eval, Unary.eval, wide, mask, shiftLimit,
        Narrow.signed, Narrow.bits, Shift.eval, Logic.eval, CC.eval, sameBits, byte, word, zero,
        Nat.shiftRight_eq_div_pow, low]
      split
      · split <;> simp <;> omega
      · simp
        omega
    simp [post]
    simp only [subject]
    simp [conditions, eval, Unary.eval, Op.eval, shiftLimit, Narrow.signed, Narrow.bits, Shift.eval, Logic.eval, wide,
      word, byte, Nat.shiftLeft_eq]
    have packed (h l : Nat) (hh : h < 256) (hl : l < 256) :
        h * 256 % 65536 ||| l = 256 * h + l := by
      have small : h * 256 < 65536 := by omega
      rw [Nat.mod_eq_of_lt small, Nat.mul_comm]
      exact (Nat.two_pow_add_eq_or_of_lt (i := 8) hl h).symm
    rw [packed _ _ (by omega) (by omega)]
    omega
