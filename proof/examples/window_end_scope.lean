-- The same ADD writes both OF and CF. The branch determines which guard runs.
namespace Vela

set_option maxRecDepth 16384 in
example : text.length = 342 ∧ subject.codeBound = 959 ∧ subject.stackWords = 15 := by decide

def changed (add sub : Op) : Function :=
  ⟨subject.pre, .ret (.bin sub
    (.bin add (.arg .rdi) (.bin (.unsigned .mul) (.arg .rsi) (.lit 2))) (.arg .rdx)), subject.post⟩

def signedAdd := changed (.arith .add) (.unsigned .sub)
def signedSub := changed (.unsigned .add) (.arith .sub)

set_option maxRecDepth 16384 in
example : decode (text.set 214 113) = some (compile signedAdd) := by rfl

set_option maxRecDepth 16384 in
example : decode (text.set 229 113) = some (compile signedSub) := by rfl

def sample (offset pairs trim : Word) : Inputs := fun r => match r with
  | .rdi => offset
  | .rsi => pairs
  | .rdx => trim
  | _ => 0

theorem cannotUseSignedOverflow : ¬ Meets signedAdd := by
  intro cert
  obtain ⟨v, done, _⟩ := ((cert.2 (sample 9223372036854775807 1 0) 0).2 rfl).2
  change none = some v at done
  contradiction

theorem cannotUseSignedSubtract : ¬ Meets signedSub := by
  intro cert
  obtain ⟨v, done, _⟩ := ((cert.2 (sample 9223372036854775808 0 1) 0).2 rfl).2
  change none = some v at done
  contradiction

theorem cannotOmitProductBound : ¬ Meets {subject with pre := subject.pre.drop 1} := by
  intro cert
  exact (cert.2 (sample 0 9223372036854775808 0) 0).1 rfl

theorem cannotOmitOffsetBound :
    ¬ Meets {subject with pre := subject.pre.take 1 ++ subject.pre.drop 2} := by
  intro cert
  obtain ⟨v, done, _⟩ := ((cert.2 (sample 18446744073709551615 1 0) 0).2 rfl).2
  change none = some v at done
  contradiction

theorem cannotOmitTrimBound : ¬ Meets {subject with pre := subject.pre.take 2} := by
  intro cert
  obtain ⟨v, done, _⟩ := ((cert.2 (sample 0 0 1) 0).2 rfl).2
  change none = some v at done
  contradiction

end Vela
#print axioms Vela.cannotUseSignedOverflow
#print axioms Vela.cannotUseSignedSubtract
#print axioms Vela.cannotOmitProductBound
#print axioms Vela.cannotOmitOffsetBound
#print axioms Vela.cannotOmitTrimBound
