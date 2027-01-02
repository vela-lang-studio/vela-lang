namespace Xeno

set_option maxRecDepth 16384 in
example : text.length = 279 ∧ subject.codeBound = 875 ∧ subject.stackWords = 8 := by decide

-- Quantify over the raw register file, including every unused high bit.
theorem be16Packed (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word) :
    execute text {initial with args := a, stack := ra :: stack, skip := 0} =
      .returned (BitVec.ofNat 64 (256 * ((a .rdi).toNat % 256) + (a .rsi).toNat % 256)) ra stack := by
  have entry : conditions a initial.r10 subject.pre = some true := rfl
  obtain ⟨v, done, post⟩ := ((object_correct.2.1.2 a initial.r10).2 entry).2
  rw [object_correct.1.2.2]
  simp only [meaning, entry, if_true, done, post, observation]
  have byte (x : Word) : (Narrow.u8.low x).toNat = x.toNat % 256 := by
    simp [Narrow.low, Narrow.signed, Narrow.bits, BitVec.toNat_ofNat]
    omega
  have wide (x : Word) :
      Format.cast (.narrow .u8) (.narrow .u16) (Narrow.u8.low x) = some (Narrow.u8.low x) := by
    simp [Format.cast, Format.limit, Format.signed, Format.bits, Narrow.signed, Narrow.bits, byte]
    omega
  simp [subject, eval, Unary.eval, Op.eval, shiftLimit, Narrow.signed, Narrow.bits, Shift.eval,
    Logic.eval, wide, byte, Nat.shiftLeft_eq] at done
  rw [← done]
  apply congrArg (fun n => Stop.returned n ra stack)
  apply BitVec.eq_of_toNat_eq
  simp [Narrow.low, Narrow.signed, Narrow.bits, BitVec.toNat_or, BitVec.toNat_ofNat]
  have small : (a .rdi).toNat % 256 * 256 < 65536 := by omega
  rw [Nat.mod_eq_of_lt small, Nat.mul_comm]
  have fields (h l : Nat) (hl : l < 256) : 256 * h ||| l = 256 * h + l :=
    (Nat.two_pow_add_eq_or_of_lt (i := 8) hl h).symm
  rw [← Nat.or_mod_two_pow (n := 64), fields _ _ (by omega)]

def otherLayout (lo width : Narrow) : Function :=
  let field := fun k r => Expr.unary (.cast (.narrow k) (.narrow .u16))
      (.unary (.low k) (.arg r))
  {subject with body := .ret (.bin (.logic .bor)
      (.unary (.low .u16) (.bin (.shift .left (some width)) (field .u8 .rdi) (.lit 8)))
      (field lo .rsi))}

-- MOVZX EAX,AX in place of MOVZX EAX,AL consumes bits outside the argument.
set_option maxRecDepth 16384 in
example : decode (text.set 58 183) = some (compile (otherLayout .u16 .u16)) := by rfl

-- The immediate is checked against the width of the left operand after the cast.
set_option maxRecDepth 16384 in
example : decode (text.set 37 8) = some (compile (otherLayout .u8 .u8)) := by rfl

theorem cannotReadMoreThanAByte : ¬ Meets (otherLayout .u16 .u16) := by
  intro cert
  let a : Inputs := fun r => match r with | .rsi => 256 | _ => 0
  obtain ⟨v, done, post⟩ := ((cert.2 a 0).2 rfl).2
  have expected : resultOf a 0 (otherLayout .u16 .u16).body = some 256 := by
    simp [a, otherLayout, eval, Unary.eval, Op.eval, shiftLimit, Narrow.signed, Narrow.bits, Shift.eval,
      Narrow.low, Logic.eval, Format.cast, Format.limit, Format.signed, Format.bits]
  have same : 256 = v := Option.some.inj (expected.symm.trans done)
  subst v
  have bad : conditions a 256 subject.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

theorem cannotUseByteShiftLimit : ¬ Meets (otherLayout .u8 .u8) := by
  intro cert
  obtain ⟨v, done, _⟩ := ((cert.2 (fun _ => 0) 0).2 rfl).2
  change none = some v at done
  contradiction

end Xeno
#print axioms Xeno.be16Packed
#print axioms Xeno.cannotReadMoreThanAByte
#print axioms Xeno.cannotUseByteShiftLimit
