
namespace Xeno.LinkCall
open Xeno.ABI

theorem linkedFits : Loaded linked .triple ∧ Sites linked .triple sites 1 168 := by
  exact ⟨⟨rfl, by decide +kernel, by decide +kernel⟩, by decide +kernel⟩

theorem linkedRegion (s : Site) (found : s ∈ sites) (limit offset size : Word) :
    Delivers linked s (.triple limit offset size) (.returns fun v =>
      v.toInt = if 0 ≤ offset.toInt ∧ 0 ≤ size.toInt ∧ offset.toInt + size.toInt ≤ limit.toInt
        then offset.toInt + size.toInt else -1) := by
  obtain ⟨target, _, pc⟩ := linkedFits.2.2.2.2 s found
  apply siteCorrect linked linkedFits.1 s target pc
  exact Xeno.regionResult (sysv limit offset size)

end Xeno.LinkCall

#print axioms Xeno.ABI.arguments3
#print axioms Xeno.LinkCall.stackLimit
#print axioms Xeno.LinkCall.adapterCorrect
#print axioms Xeno.LinkCall.siteCorrect
#print axioms Xeno.LinkCall.linkedFits
#print axioms Xeno.LinkCall.linkedRegion
