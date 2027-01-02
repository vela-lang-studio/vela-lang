namespace Borrow.Adapter
open Xeno.ABI

example : continuation linked.entry forward = linked.entry + 26 ∧
    continuation linked.bridge adapter = linked.bridge + 74 ∧
    linked.first.length = 48 ∧ linked.second.length = 76 ∧
    ∀ s ∈ sites, s.next = s.pc + 49 ∧ s.code.length = 57 ∧ s.pc + 57 < 2^64 :=
  by decide +kernel

-- A different branch distance or stack destination would clobber a local.
example : ∀ s ∈ sites, ({s with code := s.code.set 16 8} : Site).target = none ∧
    ({s with code := s.code.set 28 240} : Site).target = none ∧
    ({s with code := s.code.set 52 16} : Site).target = none ∧
    ({s with code := s.code.set 56 0x90} : Site).target = none := by decide +kernel

-- Read the wrong argument, drop too few, omit RET.
example : ∀ b ∈ [linked.first.set 9 24, linked.first.set 29 16, linked.first.set 47 0x90],
    destination linked.entry forward b = none := by decide +kernel

-- Weaken alignment, POP RCX instead of RDX, omit LEAVE.
example : ∀ b ∈ [linked.second.set 7 0xf8, linked.second.set 63 0x59, linked.second.set 74 0x90],
    destination linked.bridge adapter b = none := by decide +kernel

-- rel32 sign extension and the two address wrap boundaries.
example : callTarget 2 [] [] [0xe8, 250, 255, 255, 255] = some 1 := by decide +kernel
example : callTarget 0 [] [] [0xe8, 250, 255, 255, 255] = none := by decide +kernel
example : callTarget (2^64 - 6) [] [] [0xe8, 1, 0, 0, 0] = none := by decide +kernel
example : destination linked.bridge adapter (linked.second.set 73 255) ≠ some linked.policy :=
  by decide +kernel

-- The outer projection only accepts a real return to the saved PC.
example (s : State) (ra : Xeno.Word) : call ra (fun _ => none) s = none := by
  simp [call, push]

example (s : State) (ra : Xeno.Word) (wrong : Reply) (h : wrong.pc ≠ ra) :
    call ra (fun _ => some wrong) s = none := by
  simp [call, push, resume, h]

end Borrow.Adapter
