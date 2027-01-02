namespace Xeno

-- A negative operand encodes a byte offset as -(offset + 1).
theorem addressResult (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word) :
    if 0 ≤ (a .rdi).toInt ∨
        (0 ≤ (a .rsi).toInt ∧ (a .rsi).toInt + (-1 - (a .rdi).toInt) < 2^63) then
      ∃ v, execute text {initial with args := a, stack := ra :: stack, skip := 0} =
        .returned v ra stack ∧
        v.toInt = if 0 ≤ (a .rdi).toInt then (a .rdi).toInt
          else (a .rsi).toInt + (-1 - (a .rdi).toInt)
    else execute text {initial with args := a, stack := ra :: stack, skip := 0} = .trap := by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by split <;> simp_all
  rw [object_correct.1.2.2]
  simp [meaning, subject, conditions, eval, Op.eval, CC.eval, Bin.math, zero]
  by_cases direct : 0 ≤ (a .rdi).toInt
  · have pos : ¬ (a .rdi).toInt < 0 := by omega
    simp [direct, pos, observation]
  have neg : (a .rdi).toInt < 0 := by omega
  by_cases invalid : (a .rsi).toInt < 0
  · have bad : ¬ 0 ≤ (a .rsi).toInt := by omega
    simp [direct, neg, invalid, bad, observation]
  have base : 0 ≤ (a .rsi).toInt := by omega
  have lo := BitVec.le_toInt (a .rdi)
  have hi := BitVec.toInt_lt (x := a .rsi)
  have off : -2^63 ≤ -1 - (a .rdi).toInt ∧ -1 - (a .rdi).toInt < 2^63 := by omega
  have room : -2^63 ≤ 9223372036854775807 - (a .rsi).toInt ∧
      9223372036854775807 - (a .rsi).toInt < 2^63 := by omega
  simp only [checked, if_pos off, if_pos room]
  simp [direct, neg, invalid, base, (signFits _).mpr off, (signFits _).mpr room, observation]
  split
  · rename_i ok
    have fits : -1 - (a .rdi).toInt ≤ 9223372036854775807 - (a .rsi).toInt := by omega
    have loSum : -9223372036854775808 ≤ (a .rsi).toInt + (-1 - (a .rdi).toInt) := by omega
    have exactResult := (signFits ((a .rsi).toInt + (-1 - (a .rdi).toInt))).mpr ⟨loSum, ok⟩
    simp [fits, loSum, ok, exactResult]
  · have tooLarge : ¬ -1 - (a .rdi).toInt ≤ 9223372036854775807 - (a .rsi).toInt := by omega
    simp [tooLarge]

-- The BSS section and symbol may end exactly at the enclosing limit.
theorem bssSymbol (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word)
    (placement length value size memory : Int)
    (placed : 0 ≤ placement ∧ placement + length ≤ memory)
    (symbol : 0 ≤ value ∧ 0 ≤ size ∧ value + size ≤ length)
    (image : 0 ≤ (a .rsi).toInt ∧ (a .rsi).toInt + memory ≤ 0x7fffffff)
    (operand : a .rdi = BitVec.ofInt 64 (-placement - 1 - value)) :
    ∃ slot v, checked (-placement - 1) = some slot ∧
      checked (slot.toInt - value) = some (a .rdi) ∧
      execute text {initial with args := a, stack := ra :: stack, skip := 0} =
        .returned v ra stack ∧
      v.toInt = (a .rsi).toInt + placement + value ∧
      (a .rsi).toInt ≤ v.toInt ∧ v.toInt + size ≤ (a .rsi).toInt + memory := by
  have slot : -2^63 ≤ -placement - 1 ∧ -placement - 1 < 2^63 := by omega
  have code : -2^63 ≤ -placement - 1 - value ∧ -placement - 1 - value < 2^63 := by omega
  have exactCode : (a .rdi).toInt = -placement - 1 - value := by
    rw [operand, (signFits _).mpr code]
  have negative : ¬ 0 ≤ (a .rdi).toInt := by omega
  have fits : (a .rsi).toInt + (-1 - (a .rdi).toInt) < 2^63 := by omega
  have result := addressResult a initial ra stack
  simp only [negative, image.1, fits, and_self, or_true, if_true, if_false] at result
  obtain ⟨v, returned, exactValue⟩ := result
  refine ⟨BitVec.ofInt 64 (-placement - 1), v, if_pos slot, ?_, returned, ?_⟩
  · rw [(signFits _).mpr slot, operand]
    exact if_pos code
  · omega

end Xeno
#print axioms Xeno.addressResult
#print axioms Xeno.bssSymbol
