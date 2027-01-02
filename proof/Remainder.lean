import Init.Data.BitVec.Bitblast

-- Signed SMT comparisons and srem use the operands' original width.
-- The identities hold even for inputs rejected by the source-level checks.
namespace Xeno.Remainder

variable {w : Nat}

theorem small (x y : BitVec w) :
    (if (0#w).sle x && x.slt y then x else x.srem y) = x.srem y := by
  split
  · rename_i h
    simp only [Bool.and_eq_true, BitVec.sle_iff_toInt_le, BitVec.toInt_zero,
      BitVec.slt_iff_toInt_lt] at h
    apply BitVec.eq_of_toInt_eq
    rw [BitVec.toInt_srem, Int.tmod_eq_of_lt h.1 h.2]
  · rfl

-- The guard also rules out division by zero and the minimum / -1 trap.
theorem safe (x y : BitVec w) (hy : 0 < y.toInt) (hle : y.toInt ≤ x.toInt) :
    y.toInt ≠ 0 ∧ y.toInt ≠ -1 ∧ x.ssubOverflow y = false ∧
    (x - y).toInt = x.toInt - y.toInt := by
  have upper := BitVec.toInt_lt (x := x)
  have bound := BitVec.two_mul_toInt_lt (x := x)
  refine ⟨by omega, by omega, ?_, ?_⟩
  · simp only [BitVec.ssubOverflow, Bool.or_eq_false_iff, decide_eq_false_iff_not]
    omega
  · rw [BitVec.toInt_sub]
    apply Int.bmod_eq_self_of_le <;> rw [Int.natCast_pow] <;> simp <;> omega

theorem subtract (x y : BitVec w) (hy : 0 < y.toInt) (hle : y.toInt ≤ x.toInt) :
    (x - y).srem y = x.srem y := by
  have exactSub := (safe x y hy hle).2.2.2
  apply BitVec.eq_of_toInt_eq
  rw [BitVec.toInt_srem, BitVec.toInt_srem, exactSub,
    Int.tmod_eq_emod_of_nonneg (show 0 ≤ x.toInt by omega),
    Int.tmod_eq_emod_of_nonneg (show 0 ≤ x.toInt - y.toInt by omega),
    Int.emod_sub_cancel]

-- x is the dividend at the loop head. Both z and the current divisor y
-- are arbitrary. The equality in the guard is a bit-vector comparison.
theorem loop (x y z : BitVec w) :
    (if z == x - y && y.sle x && (0#w).slt y then x.srem y
     else if (0#w).sle z && z.slt y then z
     else z.srem y) = z.srem y := by
  rw [small]
  split
  · rename_i h
    simp only [Bool.and_eq_true, beq_iff_eq, BitVec.slt_iff_toInt_lt, BitVec.toInt_zero,
      BitVec.sle_iff_toInt_le] at h
    rw [h.1.1, subtract x y h.2 h.1.2]
  · rfl

end Xeno.Remainder

#print axioms Xeno.Remainder.small
#print axioms Xeno.Remainder.safe
#print axioms Xeno.Remainder.subtract
#print axioms Xeno.Remainder.loop
