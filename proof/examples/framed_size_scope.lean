-- Append to an exported replay. These counterexamples never use user_contract.
namespace Vela

set_option maxRecDepth 16384 in
example : (subject.layout continuation prologue).resume = 333 ∧
    (subject.layout continuation prologue).target = 503 ∧
    prologue.depth = 2 ∧ objectStackWords = 17 ∧ subject.stackWords continuation = 15 ∧
    text.length = 776 ∧ subject.codeBound continuation prologue = 2049 := by decide

set_option maxRecDepth 16384 in
theorem cannotOmitPrefix : ¬ Calls.Valid subject text continuation := by
  intro valid
  have same := congrArg Calls.Image.offset (Prod.mk.inj valid).2
  have different : (Calls.read (subject.layout continuation) text).offset ≠
      (Calls.expected subject continuation).offset := by decide
  exact different same

theorem cannotSkipAssertion : ¬Calls.Meets subject continuation
    (prologue ++ [.check (.bin (.cmp .lt) (.var 2) (.lit 4))]) := by
  intro cert
  exact ((cert.2.2 (fun _ => 0) 0).2 rfl).2

theorem cannotOverflowPrefix : ¬Calls.Meets subject continuation
    (prologue ++ [.write 2 (.bin (.arith .add) (.var 2) (.lit 9223372036854775807))]) := by
  intro cert
  exact ((cert.2.2 (fun _ => 0) 0).2 rfl).2

theorem cannotPassStaleValue : ¬Calls.Meets
    {subject with actuals := [.arg .rdi, .arg .rsi]} continuation prologue := by
  intro cert
  obtain ⟨vs, ev, _, compose⟩ := ((cert.2.2 (fun _ => 0) 0).2 rfl).2
  have same : [0, 0] = vs := Option.some.inj ev
  subst vs
  obtain ⟨w, done, post⟩ := compose 0 rfl
  have value : 4 = w := Option.some.inj done
  subst w
  have bad : conditions (fun _ => 0) 4 subject.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

theorem cannotForgetLocal : ¬Calls.Meets subject
    (some ⟨3, .ret (.bin (.arith .add) (.var 3) (.arg .rsi)), none⟩) prologue := by
  intro cert
  obtain ⟨vs, ev, _, compose⟩ := ((cert.2.2 (fun _ => 0) 0).2 rfl).2
  have same : [0, 4] = vs := Option.some.inj ev
  subst vs
  obtain ⟨w, done, post⟩ := compose 4 rfl
  have value : 4 = w := Option.some.inj done
  subst w
  have bad : conditions (fun _ => 0) 4 subject.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

end Vela
#print axioms Vela.cannotOmitPrefix
#print axioms Vela.cannotSkipAssertion
#print axioms Vela.cannotOverflowPrefix
#print axioms Vela.cannotPassStaleValue
#print axioms Vela.cannotForgetLocal
