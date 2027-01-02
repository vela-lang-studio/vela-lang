namespace Xeno.LinkCall
open Xeno.ABI

-- The two-word caller advances RSP by 16 then pushes the result.
example (n : Nat) (bp a b pad : Word) (cpu : CPU) (tail : List Word) :
    runOps pad [.discardPair, .push] ⟨n, bp, {cpu with stack := b :: a :: tail}⟩ =
      some ⟨n + 8, bp, {cpu with stack := cpu.rax :: tail}⟩ := by
  rfl

example (s : State) (ra : Word) (r : Reply) (wrong : r.pc ≠ ra) :
    resume s ra r = none := by simp [resume, wrong]

-- A pair ending on the very last machine word still fits.
example (pad bp ra a b : Word) (cpu : CPU) :
    let n := 2^64 - 80
    runOps pad adapter2.before ⟨n + 56, bp, {cpu with stack := [ra,b,a]}⟩ =
      some ⟨n + 48, word (n + 48), {cpu with
        args := sysv a b 0
        rax := b
        stack := [bp,ra,b,a]}⟩ := by
  exact arguments2 (2^64 - 80) (by decide) false (by decide) pad bp ra a b cpu []

private def shape : Kind := if sites.length = 1 then .triple else .pair

-- Modifying the first stack load, weakening alignment, skipping LEAVE or
-- changing the displacement cannot replay against the same target.
example : ∀ b ∈ [linked.code.set 7 0xf8, linked.code.set 19 8,
    linked.code.set (linked.code.length - 2) 0x90, linked.code.set (linked.code.length - 3) 255],
    destination linked.bridge shape.body b ≠ some linked.target := by decide +kernel

-- Changing the caller's target, stack cleanup or final PUSH is rejected.
example : ∀ s ∈ sites, s.target shape = some linked.bridge ∧ s.code.length = 13 ∧
    ({s with code := s.code.set 4 255} : Site).target shape ≠ some linked.bridge ∧
    ({s with code := s.code.set 8 8} : Site).target shape = none ∧
    ({s with code := s.code.set 12 0x90} : Site).target shape = none := by decide +kernel

example (i : Image) (k : Kind) (s : Site) (pad : Word) (initial : State)
    (bad : s.target k = none) : runSite i k s pad initial = .error .invalid := by
  simp [runSite, bad]

example (i : Image) (s : State) (misaligned : s.rsp % 16 ≠ 8) :
    runLeaf i s = .error .invalid := by
  simp [runLeaf, misaligned]

-- All argument reads fit, but the caller's ADD would wrap before PUSH.
example (a b : Word) : ¬ SiteSafe (2^64 - 16) [b,a] [] := by
  intro safe
  exact (show ¬ ((2^64 : Nat) - 16 + 8 * 2 < 2^64) by decide) safe.cleanup

end Xeno.LinkCall
