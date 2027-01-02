import Init.Data.BitVec.Lemmas

namespace Xeno.WordDivision

private theorem low (x : BitVec 64) (h : x >>> 32 = 0#64) :
    x.toNat < 2^32 ∧ (x.setWidth 32).toNat = x.toNat ∧ x.msb = false := by
  rw [BitVec.toNat_eq, BitVec.toNat_ushiftRight, Nat.shiftRight_eq_div_pow,
    BitVec.toNat_ofNat, Nat.zero_mod] at h
  have lt : x.toNat < 2^32 := by omega
  exact ⟨lt, by rw [BitVec.toNat_setWidth, Nat.mod_eq_of_lt lt],
    BitVec.msb_eq_false_iff_two_mul_lt.mpr (by omega)⟩

-- A zero high half in each operand permits unsigned division of the low halves.
-- The quotient fits in the destination and the signed overflow trap is unreachable.
theorem narrow (x y : BitVec 64) (hy : y ≠ 0#64) (h : (x ||| y) >>> 32 = 0#64) :
    let a := x.setWidth 32
    let b := y.setWidth 32
    b ≠ 0#32 ∧ 0 < y.toInt ∧ x.toNat / y.toNat < 2^32 ∧
    (a / b).setWidth 64 = x / y ∧ (a % b).setWidth 64 = x % y ∧
    (a / b).setWidth 64 = x.sdiv y ∧ (a % b).setWidth 64 = x.srem y := by
  rw [BitVec.ushiftRight_or_distrib, BitVec.or_eq_zero_iff] at h
  obtain ⟨lx, ex, sx⟩ := low x h.1
  obtain ⟨ly, ey, sy⟩ := low y h.2
  have q := Nat.lt_of_le_of_lt (Nat.div_le_self x.toNat y.toNat) lx
  have r := Nat.lt_of_le_of_lt (Nat.mod_le x.toNat y.toNat) lx
  have div : ((x.setWidth 32) / (y.setWidth 32)).setWidth 64 = x / y := by
    rw [BitVec.toNat_eq, BitVec.toNat_setWidth, BitVec.toNat_udiv, ex, ey,
      BitVec.toNat_udiv, Nat.mod_eq_of_lt (by omega)]
  have rem : ((x.setWidth 32) % (y.setWidth 32)).setWidth 64 = x % y := by
    rw [BitVec.toNat_eq, BitVec.toNat_setWidth, BitVec.toNat_umod, ex, ey,
      BitVec.toNat_umod, Nat.mod_eq_of_lt (by omega)]
  simp only [ne_eq, BitVec.toNat_eq, BitVec.toNat_ofNat, Nat.zero_mod] at hy
  refine ⟨?_, ?_, q, div, rem, ?_, ?_⟩
  · simpa only [ne_eq, BitVec.toNat_eq, BitVec.toNat_ofNat, Nat.zero_mod, ey] using hy
  · rw [BitVec.toInt_eq_toNat_of_msb sy]
    omega
  · rw [BitVec.sdiv_eq, sx, sy]
    exact div
  · rw [BitVec.srem_eq, sx, sy]
    exact rem

end Xeno.WordDivision

#print axioms Xeno.WordDivision.narrow
