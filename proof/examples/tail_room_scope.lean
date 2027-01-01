-- Counterexamples to whole-contract claims, independent of the supplied proof term.
namespace Vela

def badPre : Calls.Function :=
  {subject with helper := {subject.helper with pre :=
     [.bin (.cmp .le) (.lit 0) (.arg .rsi),
      .bin (.cmp .eq) (.bin (.div .quot) (.lit 0) (.arg .rsi)) (.lit 0),
      .bin (.cmp .le) (.arg .rsi) (.arg .rdi)]}}

theorem cannotIgnoreUncalledInputs : ¬Calls.Meets badPre := by
  intro cert
  exact (cert.1.2 (fun _ => 0) 0).1 rfl

def badPost : Calls.Function :=
  {subject with helper := {subject.helper with post :=
    (Expr.choose (.bin (.cmp .ne) .result (.lit (-1))) (.lit 1)
     (.bin (.cmp .eq) (.bin (.div .quot) (.lit 1) (.lit 0)) (.lit 0)))
       :: subject.helper.post}}

theorem cannotIgnoreUnreturnedResults : ¬Calls.Meets badPost := by
  intro cert
  exact ((cert.1.2 (fun _ => 0) 0).2 rfl).1 (-1) rfl

theorem cannotIgnoreInvalidInput : ¬Calls.Meets
    {subject with actuals := [.arg .rdi, .arg .rsi]} := by
  intro cert
  let input : Inputs := fun r => match r with | .rsi => 1 | _ => 0
  obtain ⟨vs, ev, pre, _⟩ := ((cert.2.2 input 0).2 rfl).2
  have same : [0,1] = vs := Option.some.inj ev
  rw [← same] at pre
  have bad : conditions (Calls.assign input Calls.registers [0,1]) 0 subject.helper.pre = some false := rfl
  rw [bad] at pre
  contradiction


def weak : Calls.Function :=
  {subject with helper := {subject.helper with post := [.bin (.cmp .ge) .result (.lit 0)]}}

theorem cannotWeakenLeafContract : ¬Calls.Meets weak := by
  intro cert
  let input : Inputs := fun r => match r with | .rsi => 1 | _ => 0
  obtain ⟨_, _, _, post⟩ := ((cert.2.2 input 0).2 rfl).2
  have bad : conditions input 1 weak.post = some false := by
    simp [input, weak, subject, conditions, eval, Op.eval, Bin.math, checked, CC.eval, Option.bind]
    <;> decide
  have invalid := post 1 rfl
  rw [bad] at invalid
  cases Option.some.inj invalid
end Vela
#print axioms Vela.cannotIgnoreUncalledInputs
#print axioms Vela.cannotIgnoreUnreturnedResults
#print axioms Vela.cannotIgnoreInvalidInput
#print axioms Vela.cannotWeakenLeafContract
