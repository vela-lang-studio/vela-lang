-- Append to the complete replay. These statements refute altered obligations
-- without using the example's contract proof.
namespace Vela

set_option maxRecDepth 16384 in
example : (subject.layout continuation).resume = 136 ∧
    (subject.layout continuation).target = 402 ∧
    subject.stackWords continuation = 15 ∧
    text.length = 757 ∧ subject.codeBound continuation = 2028 := by decide

def request (n : Word) : Inputs := fun r => match r with
  | .rdi => 3
  | .rsi => n
  | _ => 0

theorem cannotIgnoreGrant : ¬Calls.Meets subject (some ⟨2, .ret (.arg .rdi), none⟩) := by
  intro cert
  obtain ⟨vs, ev, _, compose⟩ := ((cert.2.2 (request 2) 0).2 rfl).2
  have same : [2, 3] = vs := Option.some.inj ev
  subst vs
  obtain ⟨w, done, post⟩ := compose 2 rfl
  have returned : 3 = w := Option.some.inj done
  subst w
  have bad : conditions (request 2) 3 subject.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

theorem cannotTrapAfterGrant : ¬Calls.Meets subject
    (some ⟨2, .ret (.bin (.div .quot) (.arg .rdi) (.var 2)), none⟩) := by
  intro cert
  obtain ⟨vs, ev, _, compose⟩ := ((cert.2.2 (request 0) 0).2 rfl).2
  have same : [0, 3] = vs := Option.some.inj ev
  subst vs
  obtain ⟨w, done, _⟩ := compose 0 rfl
  change none = some w at done
  exact Option.noConfusion done

def weakGrant : Calls.Function :=
  {subject with helper := {subject.helper with post := [.bin (.cmp .ge) .result (.lit 0)]}}

theorem cannotUseWeakGrant : ¬Calls.Meets weakGrant continuation := by
  intro cert
  obtain ⟨_, _, _, compose⟩ := ((cert.2.2 (request 2) 0).2 rfl).2
  obtain ⟨w, done, post⟩ := compose 1 rfl
  have returned : 2 = w := Option.some.inj done
  subst w
  have bad : conditions (request 2) 2 weakGrant.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

end Vela
#print axioms Vela.cannotIgnoreGrant
#print axioms Vela.cannotTrapAfterGrant
#print axioms Vela.cannotUseWeakGrant
