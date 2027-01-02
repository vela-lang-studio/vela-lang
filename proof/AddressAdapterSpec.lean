
namespace Xeno.LinkCall
open Xeno.ABI

theorem linkedFits : Loaded linked .pair ∧ Sites linked .pair sites 2 136 := by
  exact ⟨⟨rfl, by decide +kernel, by decide +kernel⟩, by decide +kernel⟩

theorem linkedAddress (s : Site) (found : s ∈ sites) (addr bss : Word) :
    Delivers linked s (.pair addr bss)
      (if 0 ≤ addr.toInt ∨ (0 ≤ bss.toInt ∧ bss.toInt + (-1 - addr.toInt) < 2^63) then
        .returns fun v => v.toInt = if 0 ≤ addr.toInt then addr.toInt else bss.toInt + (-1 - addr.toInt)
      else .traps) := by
  obtain ⟨target, _, pc⟩ := linkedFits.2.2.2.2 s found
  apply siteCorrect linked linkedFits.1 s target pc
  intro cpu ra stack
  have result := Xeno.addressResult (sysv addr bss 0) cpu ra stack
  simp only [sysv] at result
  split
  · rw [if_pos ‹_›] at result
    exact result
  · rw [if_neg ‹_›] at result
    exact result

theorem linkedBss (s : Site) (found : s ∈ sites) (addr bss : Word)
    (placement length value size memory : Int)
    (placed : 0 ≤ placement ∧ placement + length ≤ memory)
    (symbol : 0 ≤ value ∧ 0 ≤ size ∧ value + size ≤ length)
    (image : 0 ≤ bss.toInt ∧ bss.toInt + memory ≤ 0x7fffffff)
    (operand : addr = BitVec.ofInt 64 (-placement - 1 - value)) :
    Delivers linked s (.pair addr bss) (.returns fun v =>
      ∃ slot, checked (-placement - 1) = some slot ∧ checked (slot.toInt - value) = some addr ∧
        v.toInt = bss.toInt + placement + value ∧
        bss.toInt ≤ v.toInt ∧ v.toInt + size ≤ bss.toInt + memory) := by
  obtain ⟨target, _, pc⟩ := linkedFits.2.2.2.2 s found
  apply siteCorrect linked linkedFits.1 s target pc
  intro cpu ra stack
  obtain ⟨slot, v, ok, encoded, returned, post⟩ :=
    Xeno.bssSymbol (sysv addr bss 0) cpu ra stack placement length value size memory
      placed symbol image operand
  exact ⟨v, returned, slot, ok, encoded, post⟩

end Xeno.LinkCall

#print axioms Xeno.ABI.arguments2
#print axioms Xeno.LinkCall.stackLimit
#print axioms Xeno.LinkCall.adapterCorrect
#print axioms Xeno.LinkCall.siteCorrect
#print axioms Xeno.LinkCall.linkedFits
#print axioms Xeno.LinkCall.linkedAddress
#print axioms Xeno.LinkCall.linkedBss
