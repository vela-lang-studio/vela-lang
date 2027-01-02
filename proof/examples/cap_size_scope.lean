-- Append to a complete cap_size replay. Neither counterexample uses user_contract.
namespace Xeno

set_option maxRecDepth 16384 in
example : text.length = 300 ∧ subject.codeBound = 847 ∧ subject.stackWords = 6 := by decide

def signedBody : Function :=
  ⟨[], .choose (.bin (.cmp .gt) (.arg .rdi) (.arg .rsi))
      (.ret (.arg .rsi)) (.ret (.arg .rdi)), subject.post⟩

def signedBound : Function :=
  {subject with post := .bin (.cmp .le) .result (.arg .rsi) :: subject.post.drop 1}

-- Both replacement instructions are legal and have the same width.
set_option maxRecDepth 16384 in
example : decode (text.set 32 79) = some (compile signedBody) := by rfl

set_option maxRecDepth 16384 in
example : decode (text.set 89 78) = some (compile signedBound) := by rfl

def highBit : Word := 9223372036854775808

theorem cannotCompareSigned : ¬ Meets signedBody := by
  intro cert
  let a : Inputs := fun r => match r with | .rdi => highBit | _ => 1
  obtain ⟨v, done, post⟩ := ((cert.2 a 0).2 rfl).2
  have same : highBit = v := Option.some.inj done
  subst v
  have bad : conditions a highBit signedBody.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

theorem cannotAssertSignedBound : ¬ Meets signedBound := by
  intro cert
  let a : Inputs := fun r => match r with | .rsi => highBit | _ => 1
  obtain ⟨v, done, post⟩ := ((cert.2 a 0).2 rfl).2
  have same : 1 = v := Option.some.inj done
  subst v
  have bad : conditions a 1 signedBound.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

end Xeno
#print axioms Xeno.cannotCompareSigned
#print axioms Xeno.cannotAssertSignedBound
