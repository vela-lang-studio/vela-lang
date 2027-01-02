import Init.Data.BitVec.Bitblast

namespace Xeno.BoundedArithmetic

-- One fewer signed bit in each operand leaves room for one addition or subtraction.
def Bounded (x : Int) : Prop := -(2^62) ≤ x ∧ x < 2^62

theorem literal (n : Int) (lo : -(2^62) ≤ n) (hi : n < 2^62) :
    (BitVec.ofInt 64 n).toInt = n ∧ Bounded (BitVec.ofInt 64 n).toInt := by
  rw [BitVec.toInt_ofInt_eq_self (by decide) (by omega) (by omega)]
  exact ⟨rfl, lo, hi⟩

private theorem halve (n d : Int) (hn : 0 ≤ n) (hd : 2 ≤ d) :
    0 ≤ n.tdiv d ∧ n.tdiv d * 2 ≤ n := by
  have h := Int.tdiv_nonneg hn (by omega : 0 ≤ d)
  refine ⟨h, Int.le_trans (Int.mul_le_mul_of_nonneg_left hd h) ?_⟩
  rw [Int.tdiv_eq_ediv_of_nonneg hn]
  exact Int.ediv_mul_le n (by omega)

-- Truncation towards zero matters for negative dividends, including INT64_MIN.
theorem quotient (x d : BitVec 64) (hd : 2 ≤ d.toInt) :
    (x.sdiv d).toInt = x.toInt.tdiv d.toInt ∧ Bounded (x.sdiv d).toInt := by
  have ne : d ≠ -1#64 := by
    intro e
    rw [e, show (-1#64).toInt = -1 by decide] at hd
    omega
  rw [BitVec.toInt_sdiv_of_ne_or_ne x d (.inr ne)]
  have lo := x.le_toInt
  have hi := BitVec.toInt_lt (x := x)
  unfold Bounded
  by_cases hx : 0 ≤ x.toInt
  · have q := halve _ _ hx hd
    omega
  · have q := halve (-x.toInt) _ (by omega) hd
    rw [Int.neg_tdiv] at q
    omega

theorem remainder (x d : BitVec 64) (pos : 0 < d.toInt) (hi : d.toInt ≤ 2^62) :
    (x.srem d).toInt = x.toInt.tmod d.toInt ∧ Bounded (x.srem d).toInt := by
  rw [BitVec.toInt_srem]
  have lo := Int.lt_tmod_of_pos x.toInt pos
  have top := Int.tmod_lt_of_pos x.toInt pos
  unfold Bounded
  omega

-- A positive mask below 2^62 clears both top bits even for a negative x.
theorem mask (x d : BitVec 64) (pos : 0 < d.toInt) (hi : d.toInt < 2^62) :
    (x &&& d).msb = false ∧ Bounded (x &&& d).toInt := by
  have clear : d.msb = false := by
    cases h : d.msb with
    | false => rfl
    | true =>
      have := BitVec.toInt_neg_of_msb_true h
      omega
  rw [BitVec.toInt_eq_toNat_of_msb clear] at hi
  have le : (x &&& d).toNat ≤ d.toNat := by
    rw [BitVec.toNat_and]
    exact Nat.and_le_right
  have top : (x &&& d).msb = false :=
    BitVec.msb_eq_false_iff_two_mul_lt.mpr (by omega)
  rw [BitVec.toInt_eq_toNat_of_msb top]
  exact ⟨top, by unfold Bounded; omega⟩

theorem addSub (a b : Int) (ha : Bounded a) (hb : Bounded b) :
    -(2^63) ≤ a + b ∧ a + b < 2^63 ∧ -(2^63) ≤ a - b ∧ a - b < 2^63 := by
  unfold Bounded at *
  omega

-- A divisor of one, a larger remainder divisor or mask, and a negative mask
-- can each cause overflow when paired with a value in the permitted range.
theorem counterexamples :
    (-(2^63) : Int).tdiv 1 - 1 < -(2^63) ∧
    (2^62 : Int).tmod (2^62 + 1) - -(2^62) ≥ 2^63 ∧
    ((-1#64) &&& (BitVec.ofNat 64 (2^62))).toInt - -(2^62) ≥ 2^63 ∧
    ((-1#64) &&& (BitVec.intMin 64)).toInt - 1 < -(2^63) ∧
    (2^62 : Int) - -(2^62) ≥ 2^63 ∧ (-(2^62) - 1 : Int) + -(2^62) < -(2^63) := by
  decide

end Xeno.BoundedArithmetic

#print axioms Xeno.BoundedArithmetic.literal
#print axioms Xeno.BoundedArithmetic.quotient
#print axioms Xeno.BoundedArithmetic.remainder
#print axioms Xeno.BoundedArithmetic.mask
#print axioms Xeno.BoundedArithmetic.addSub
#print axioms Xeno.BoundedArithmetic.counterexamples
