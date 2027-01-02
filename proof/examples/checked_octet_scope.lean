namespace Xeno

set_option maxRecDepth 16384 in
example : text.length = 157 ∧ subject.codeBound = 483 ∧ subject.stackWords = 2 := by decide

theorem checkedOctetRejectsOverflow (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word)
    (outside : 255 < (a .rdi).toNat % 65536) :
    execute text {initial with args := a, stack := ra :: stack, skip := 0} = .trap := by
  have bad : conditions a initial.r10 subject.pre = some false := by
    have bound : ¬ (a .rdi).toNat % 65536 % 18446744073709551616 ≤ 255 := by omega
    simp [subject, conditions, eval, Op.eval, UCC.eval, Unary.eval, Narrow.low,
      Narrow.signed, Narrow.bits, Format.cast, Format.bits, Format.limit, Format.signed, bound]
  rw [object_correct.1.2.2]
  simp [meaning, bad, observation]

-- A MOVZX of AL in place of AX makes the precondition accept 256.
def weakOctet : Function :=
  {subject with pre := [.bin (.ucmp .le) (.unary (.low .u8) (.arg .rdi))
      (.unary (.cast .i64 (.narrow .u16)) (.lit 255))]}

set_option maxRecDepth 16384 in
example : decode (text.set 4 182) = some (compile weakOctet) := by rfl

theorem cannotIgnoreUpperByte : ¬ Meets weakOctet := by
  intro cert
  obtain ⟨v, done, _⟩ := ((cert.2 (fun _ => 256) 0).2 rfl).2
  change none = some v at done
  contradiction

end Xeno
#print axioms Xeno.checkedOctetRejectsOverflow
#print axioms Xeno.cannotIgnoreUpperByte
