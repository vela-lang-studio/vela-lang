namespace Xeno

set_option maxRecDepth 16384 in
example : text.length = 238 ∧ subject.codeBound = 959 ∧ subject.stackWords = 7 := by decide

def extraByte : Function :=
  let field := fun k r => Expr.unary (.cast (.narrow k) .i64) (.unary (.low k) (.arg r))
  let last := Expr.unary (.cast .u64 .i64)
    (.unary (.cast (.narrow .u32) .u64) (.unary (.low .u32) (.arg .r9)))
  let rest := [field .u8 .rsi, field .i16 .rdx, field .u16 .rcx, field .i32 .r8, last]
  {subject with body := .ret (rest.foldl (.bin (.arith .add)) (field .i16 .rdi))}

-- MOVSX RAX,AX instead of MOVSX RAX,AL changes one byte.
set_option maxRecDepth 16384 in
example : decode (text.set 5 191) = some (compile extraByte) := by rfl

theorem cannotSignExtendOneMoreByte : ¬ Meets extraByte := by
  intro cert
  let a : Inputs := fun r => match r with
    | .rdi => 32767
    | .rsi => 255
    | .rdx => 32767
    | .rcx => 65535
    | .r8 => 2147483647
    | .r9 => 4294967295
  obtain ⟨v, done, post⟩ := ((cert.2 a 0).2 rfl).2
  have out : resultOf a 0 extraByte.body = some 6442582266 := by
    simp [a, extraByte, eval, Op.eval, Unary.eval, Format.cast, Format.limit, Format.signed,
      Format.bits, Narrow.low, Narrow.bits, Narrow.signed, checked, Bin.math]
  have same : 6442582266 = v := Option.some.inj (out.symm.trans done)
  subst v
  have bad : conditions a 6442582266 subject.post = some false := by rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

end Xeno
#print axioms Xeno.cannotSignExtendOneMoreByte
