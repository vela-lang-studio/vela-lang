namespace Vela

set_option maxRecDepth 16384 in
example : (subject.layout continuation).resume = 38 ∧ (subject.layout continuation).target = 130 ∧
    objectStackWords = 9 ∧ text.length = 190 ∧ subject.codeBound continuation = 659 := by decide

theorem receiveAnyByte (a : Inputs) (raw : Word) :
    Calls.nextValue continuation a raw = some (Narrow.u8.low raw) := by
  simp [continuation, eval, Unary.eval, update, Narrow.widen]

def receiving (width : Option Narrow) : Calls.Suffix :=
  continuation.map fun b => {b with width}

-- Widening MOVZX EAX,AL to MOVZX EAX,AX still decodes and preserves layout.
set_option maxRecDepth 16384 in
example : Calls.Valid subject (text.set 52 183) (receiving (some .u16)) := by rfl

-- With input zero, a leaf returning 256 satisfies the low-byte contract.
-- A caller that propagates bit 8 cannot prove its i64 result equals zero.
private theorem cannotPassPadding (width : Option Narrow)
    (padding : Calls.nextValue (receiving width) (fun _ => 0) 256 = some 256) :
    ¬ Calls.Meets subject (receiving width) := by
  intro cert
  let a : Inputs := fun _ => 0
  obtain ⟨vs, ev, _, compose⟩ := ((cert.2.2 a 0).2 rfl).2
  have same : [0] = vs := Option.some.inj ev
  subst vs
  obtain ⟨w, done, post⟩ := compose 256 rfl
  have returned : 256 = w := Option.some.inj (padding.symm.trans done)
  subst w
  have bad : conditions a 256 subject.post = some false := rfl
  exact Bool.false_ne_true (Option.some.inj (bad.symm.trans post))

theorem cannotOmitExtension : ¬ Calls.Meets subject (receiving none) :=
  cannotPassPadding none rfl

theorem cannotReceiveExtraByte : ¬ Calls.Meets subject (receiving (some .u16)) :=
  cannotPassPadding (some .u16) rfl

end Vela
#print axioms Vela.receiveAnyByte
#print axioms Vela.cannotOmitExtension
#print axioms Vela.cannotReceiveExtraByte
