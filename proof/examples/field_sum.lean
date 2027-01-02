by
  have wide (x : Word) :
      Format.cast (.narrow .u32) .u64 (Narrow.u32.low x) = some (Narrow.u32.low x) := by
    simp [Format.castTest, Format.low, Format.signed, Narrow.signed]
  have last (x : Word) :
      Format.cast .u64 .i64 (Narrow.u32.low x) = some (Narrow.u32.low x) := by
    have bound := Narrow.u32.range x
    simp [Format.min, Format.limit, Format.signed, Narrow.signed] at bound
    simp [Format.castTest, Format.signed, Format.low, bound.1]
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    have ha := Narrow.i8.range (a .rdi)
    have hb := Narrow.u8.range (a .rsi)
    have hc := Narrow.i16.range (a .rdx)
    have hd := Narrow.u16.range (a .rcx)
    have he := Narrow.i32.range (a .r8)
    have hf := Narrow.u32.range (a .r9)
    simp [Format.min, Format.limit, Format.bits, Format.signed,
      Narrow.bits, Narrow.signed] at ha hb hc hd he hf
    simp [subject, conditions, eval, Unary.eval, Op.eval, Bin.math, CC.eval, wide, last,
      Narrow.widen, zero]
    constructor
    · intro v
      rcases Classical.em (v.toInt < -2147516544) with tooLow | ok
      · simp [tooLow]
      · simp [ok, zero]
        split <;> simp
    · have add (x y : Word) (fits : -2^63 ≤ x.toInt + y.toInt ∧ x.toInt + y.toInt < 2^63) :
          ∃ v, checked (x.toInt + y.toInt) = some v ∧ v.toInt = x.toInt + y.toInt := by
        exact ⟨BitVec.ofInt 64 _, if_pos fits, (signFits _).mpr fits⟩
      obtain ⟨ab, p, hp⟩ := add (Narrow.i8.low (a .rdi)) (Narrow.u8.low (a .rsi)) (by omega)
      obtain ⟨abc, q, hq⟩ := add ab (Narrow.i16.low (a .rdx)) (by omega)
      obtain ⟨abcd, r, hr⟩ := add abc (Narrow.u16.low (a .rcx)) (by omega)
      obtain ⟨abcde, s, hs⟩ := add abcd (Narrow.i32.low (a .r8)) (by omega)
      obtain ⟨total, t, ht⟩ := add abcde (Narrow.u32.low (a .r9)) (by omega)
      have lo : ¬ total.toInt < -2147516544 := by omega
      have hi : total.toInt ≤ 6442549626 := by omega
      exact ⟨total, by simp [p, q, r, s, t], by simp [lo, hi]⟩
