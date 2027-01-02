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

def divideBits (d r : Nat) : Nat → Nat × Nat
  | 0 => (0, r)
  | n + 1 =>
    let (q, t) := divideBits d r n
    if t ≥ d - t then (q + q + 1, t - (d - t)) else (q + q, t + t)

-- Starting with r = 2^shift, 64 iterations give the unrounded multiplier.
-- Neither the remainder nor the partial quotient needs a wider accumulator.
theorem bits (d r n : Nat) (hr : r < d) :
    (divideBits d r n).1 = r * 2^n / d ∧
    (divideBits d r n).2 < d ∧ (divideBits d r n).1 < 2^n := by
  have inv : ∀ i, let (q, t) := divideBits d r i
      q * d + t = r * 2^i ∧ t < d ∧ q < 2^i := by
    intro i
    induction i with
    | zero => simp [divideBits, hr]
    | succ i ih =>
      rw [divideBits]
      generalize divideBits d r i = v at ih ⊢
      obtain ⟨q, t⟩ := v
      simp only [Nat.pow_succ, ← Nat.mul_assoc] at ih ⊢
      split <;> simp only [Nat.add_mul, Nat.one_mul] <;> omega
  specialize inv n
  generalize divideBits d r n = v at inv ⊢
  obtain ⟨q, t⟩ := v
  dsimp only at inv ⊢
  exact ⟨(Nat.div_eq_of_lt_le (by omega) (by rw [Nat.add_mul, Nat.one_mul]; omega)).symm,
    inv.2⟩

private theorem floor (y q p d : Int) (hp : 0 < p) (hd : 0 < d)
    (lo : q * d * p ≤ y * d) (hi : y * d < (q + 1) * d * p) : y / p = q := by
  rw [Int.mul_right_comm] at lo hi
  have bot := (Int.le_ediv_iff_mul_le hp).mpr (Int.le_of_mul_le_mul_right lo hd)
  have top := (Int.ediv_lt_iff_lt_mul hp).mpr (Int.lt_of_mul_lt_mul_right hi (Int.le_of_lt hd))
  omega

-- For signed 64-bit x, p = 2^(64+s) and d ≤ 2^(s+1) imply the two product bounds.
-- The strict upper rounding also covers exactly divisible negative inputs.
theorem reciprocal (x d p : Int) (hd : 0 < d) (hp : 0 < p)
    (lo : -p ≤ x * d) (hi : x * d < p) :
    let m := p / d + 1
    let q := x * m / p + if x < 0 then 1 else 0
    q = x.tdiv d ∧ x - q * d = x.tmod d := by
  let m := p / d + 1
  have pos : 0 < m * d - p := by
    have h : p < m * d := Int.lt_ediv_add_one_mul_self p hd
    omega
  have bound : m * d - p ≤ d := by
    have h := Int.ediv_mul_le p (Int.ne_of_gt hd)
    unfold m
    rw [Int.add_mul, Int.one_mul]
    omega
  have exactQ : x * m / p + (if x < 0 then 1 else 0) = x.tdiv d := by
    by_cases hx : x < 0
    · let k := -x / d
      have l : (-k - 1) * d + 1 ≤ x := by
        have h : -x < (k + 1) * d := Int.lt_ediv_add_one_mul_self (-x) hd
        rw [Int.add_mul] at h
        rw [Int.sub_mul, Int.neg_mul]
        omega
      have u : x ≤ (-k - 1 + 1) * d := by
        have h : k * d ≤ -x := Int.ediv_mul_le (-x) (Int.ne_of_gt hd)
        rw [Int.sub_add_cancel, Int.neg_mul]
        omega
      have left := Int.mul_le_mul_of_nonneg_right l (Int.le_of_lt hp)
      have right := Int.mul_le_mul_of_nonneg_right u (Int.le_of_lt hp)
      rw [Int.add_mul, Int.one_mul] at left
      have a := Int.mul_le_mul_of_nonpos_left (Int.le_of_lt hx) bound
      have b := Int.mul_lt_mul_of_neg_left pos hx
      rw [Int.mul_sub, ← Int.mul_assoc] at a b
      have h := floor (x * m) (-k - 1) p d hp hd (by omega) (by omega)
      have r := Int.neg_tdiv x d
      rw [Int.tdiv_eq_ediv_of_nonneg (by omega : 0 ≤ -x)] at r
      rw [if_pos hx]
      omega
    · have l := Int.ediv_mul_le x (Int.ne_of_gt hd)
      have u : x + 1 ≤ (x / d + 1) * d := by
        have := Int.lt_ediv_add_one_mul_self x hd
        omega
      have left := Int.mul_le_mul_of_nonneg_right l (Int.le_of_lt hp)
      have right := Int.mul_le_mul_of_nonneg_right u (Int.le_of_lt hp)
      rw [Int.add_mul, Int.one_mul] at right
      have a := Int.mul_nonneg (by omega : 0 ≤ x) (Int.le_of_lt pos)
      have b := Int.mul_le_mul_of_nonneg_left bound (by omega : 0 ≤ x)
      rw [Int.mul_sub, ← Int.mul_assoc] at a b
      rw [if_neg hx, Int.add_zero, Int.tdiv_eq_ediv_of_nonneg (by omega : 0 ≤ x)]
      exact floor (x * m) (x / d) p d hp hd (by omega) (by omega)
  refine ⟨exactQ, ?_⟩
  rw [exactQ, Int.tmod_def, Int.mul_comm d]

end Xeno.WordDivision

#print axioms Xeno.WordDivision.narrow
#print axioms Xeno.WordDivision.bits
#print axioms Xeno.WordDivision.reciprocal
