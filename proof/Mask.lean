import Std.Tactic.BVDecide

-- These identities justify local value transformations after the operand
-- has been evaluated. They do not assume or prove range propagation or decoding.
namespace Direct.Mask

theorem upperBound (x mask : BitVec 64) (h : mask < 0x8000000000000000) :
    x &&& mask ≤ mask ∧ (x &&& mask) < 0x8000000000000000 := by
  bv_decide

theorem wordAnd (x : BitVec 64) (mask : BitVec 32) :
    (x.setWidth 32 &&& mask).setWidth 64 = x &&& mask.setWidth 64 := by
  bv_decide

theorem zeroExtendByte (x : BitVec 64) :
    (x.setWidth 8).setWidth 64 = x &&& 0xff := by
  bv_decide

theorem zeroExtendShort (x : BitVec 64) :
    (x.setWidth 16).setWidth 64 = x &&& 0xffff := by
  bv_decide

theorem zeroExtendWord (x : BitVec 64) :
    (x.setWidth 32).setWidth 64 = x &&& 0xffffffff := by
  bv_decide

theorem narrowed8 (x : BitVec 64) :
    (x ≤ 255 → (x.setWidth 8).setWidth 64 = x) ∧
    (x ≤ 127 → (x.setWidth 8).signExtend 64 = x) := by
  bv_decide

theorem narrowed16 (x : BitVec 64) :
    (x ≤ 65535 → (x.setWidth 16).setWidth 64 = x) ∧
    (x ≤ 32767 → (x.setWidth 16).signExtend 64 = x) := by
  bv_decide

theorem narrowed32 (x : BitVec 64) :
    (x ≤ 4294967295 → (x.setWidth 32).setWidth 64 = x) ∧
    (x ≤ 2147483647 → (x.setWidth 32).signExtend 64 = x) := by
  bv_decide

end Direct.Mask
