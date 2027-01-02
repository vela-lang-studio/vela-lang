import Std
import Lean.Elab.Term

namespace Xeno

abbrev Word := BitVec 64

inductive Arg where
  | rdi | rsi | rdx | rcx | r8 | r9

abbrev Inputs := Arg → Word

inductive Bin where
  | add | sub | mul

def Bin.math (x y : Int) : Bin → Int
  | .add => x + y
  | .sub => x - y
  | .mul => x * y

def checked (z : Int) : Option Word :=
  if -2^63 ≤ z ∧ z < 2^63 then some (BitVec.ofInt 64 z) else none

inductive CC where
  | eq | ne | lt | le | gt | ge

def CC.eval (x y : Int) : CC → Bool
  | .eq => decide (x = y)
  | .ne => decide (x ≠ y)
  | .lt => decide (x < y)
  | .le => decide (x ≤ y)
  | .gt => decide (x > y)
  | .ge => decide (x ≥ y)

structure Flags where
  overflow : Bool
  zero : Bool
  sign : Bool
  carry : Bool

def flagsAfter (r : Word) (full : Int) : Flags :=
  ⟨decide (r.toInt ≠ full), decide (r.toInt = 0), decide (r.toInt < 0), false⟩

def CC.holds (f : Flags) : CC → Bool
  | .eq => f.zero
  | .ne => !f.zero
  | .lt => f.sign != f.overflow
  | .le => f.zero || (f.sign != f.overflow)
  | .gt => !f.zero && (f.sign == f.overflow)
  | .ge => f.sign == f.overflow

theorem compareFlags (x y : Word) :
    let f := flagsAfter (x-y) (x.toInt-y.toInt)
    f.zero = decide (x.toInt = y.toInt) ∧ (f.sign != f.overflow) = decide (x.toInt < y.toInt) := by
  have xl := BitVec.le_toInt x
  have xh := BitVec.toInt_lt (x := x)
  have yl := BitVec.le_toInt y
  have yh := BitVec.toInt_lt (x := y)
  simp only [flagsAfter, BitVec.toInt_sub, Int.bmod_def]
  split <;> constructor <;> apply Bool.eq_iff_iff.mpr <;> simp <;> omega

theorem compareCorrect (x y : Word) (c : CC) :
    c.holds (flagsAfter (x-y) (x.toInt-y.toInt)) = c.eval x.toInt y.toInt := by
  have h := compareFlags x y
  let f := flagsAfter (x-y) (x.toInt-y.toInt)
  have eq : (f.sign == f.overflow) = decide (x.toInt ≥ y.toInt) := by
    have notNe : (f.sign == f.overflow) = (!(f.sign != f.overflow)) := by
      cases f.sign <;> cases f.overflow <;> rfl
    have lt : (f.sign != f.overflow) = decide (x.toInt < y.toInt) := h.2
    rw [notNe, lt]
    apply Bool.eq_iff_iff.mpr
    simp
  dsimp [f] at eq
  cases c <;> simp only [CC.holds, CC.eval, h.1, h.2, eq] <;>
    apply Bool.eq_iff_iff.mpr <;> simp <;> omega

def Bin.machine (x y : Word) : Bin → Word
  | .add => x + y
  | .sub => x - y
  | .mul => x * y

def Bin.flags (x y : Word) (op : Bin) : Flags :=
  let f := flagsAfter (op.machine x y) (op.math x.toInt y.toInt)
  {f with carry := match op with
    | .add => decide (2^64 ≤ x.toNat + y.toNat)
    | .sub => decide (x.toNat < y.toNat)
    | .mul => f.overflow}

def Bin.unsigned (x y : Nat) : Bin → Option Word
  | .add => if x+y < 2^64 then some (BitVec.ofNat 64 (x+y)) else none
  | .sub => if y ≤ x then some (BitVec.ofNat 64 (x-y)) else none
  | .mul => if x*y < 2^64 then some (BitVec.ofNat 64 (x*y)) else none

def productHigh (x y : Word) : Word := BitVec.ofNat 64 (x.toNat * y.toNat / 2^64)

-- MUL defines CF and OF from the high word. Other flags go unread.
def Bin.unsignedFlags (x y : Word) (op : Bin) : Flags :=
  match op with
  | .mul =>
    let high := decide (productHigh x y ≠ 0)
    ⟨high, false, false, high⟩
  | _ => op.flags x y

-- CMP sets both the signed condition flags and CF for an unsigned borrow.
def subtractFlags (x y : Word) : Flags :=
  Bin.flags x y .sub

theorem signedComparison (x y : Word) (c : CC) :
    c.holds (subtractFlags x y) = c.eval x.toInt y.toInt := by
  rw [← compareCorrect]
  cases c <;> rfl

theorem sameBits (x y : Word) : x.toInt = y.toInt ↔ x.toNat = y.toNat := by
  rw [BitVec.toInt_inj]
  exact ⟨congrArg BitVec.toNat, BitVec.eq_of_toNat_eq⟩

-- Equal and not-equal already use the same ZF regardless of interpretation.
inductive UCC where
  | lt | le | gt | ge

def UCC.eval (x y : Nat) : UCC → Bool
  | .lt => decide (x < y)
  | .le => decide (x ≤ y)
  | .gt => decide (x > y)
  | .ge => decide (x ≥ y)

def UCC.holds (f : Flags) : UCC → Bool
  | .lt => f.carry
  | .le => f.carry || f.zero
  | .gt => !f.carry && !f.zero
  | .ge => !f.carry

theorem unsignedComparison (x y : Word) (c : UCC) :
    c.holds (subtractFlags x y) = c.eval x.toNat y.toNat := by
  have eq : (subtractFlags x y).zero = decide (x.toNat = y.toNat) := by
    apply Bool.eq_iff_iff.mpr
    change (flagsAfter (x-y) (x.toInt-y.toInt)).zero = true ↔ _
    simp only [(compareFlags x y).1, decide_eq_true_eq, sameBits]
  have cf : (subtractFlags x y).carry = decide (x.toNat < y.toNat) := rfl
  cases c <;> simp only [UCC.holds, UCC.eval, eq, cf] <;>
    apply Bool.eq_iff_iff.mpr <;> simp <;> omega

inductive Logic where
  | band | bor | bxor

def Logic.eval (x y : Nat) : Logic → Nat
  | .band => x &&& y
  | .bor => x ||| y
  | .bxor => x ^^^ y

inductive Shift where
  | left | right | logical

def Shift.eval (x : Word) (n : Nat) : Shift → Word
  | .left => BitVec.ofNat 64 (x.toNat <<< n)
  | .right => BitVec.ofInt 64 (x.toInt >>> n)
  | .logical => BitVec.ofNat 64 (x.toNat >>> n)

inductive Division where
  | quot | rem

def Division.eval (x y : Int) (op : Division) : Option Word :=
  if y = 0 ∨ (x = -2^63 ∧ y = -1) then none else
    some (BitVec.ofInt 64 (match op with
      | .quot => x.tdiv y
      | .rem => x.tmod y))

def Division.unsigned (x y : Nat) (op : Division) : Option Word :=
  if y = 0 then none else
    some (BitVec.ofNat 64 (match op with
      | .quot => x / y
      | .rem => x % y))

-- A C caller only promises the low bits of a narrow INTEGER argument.
inductive Narrow where
  | i8 | u8 | i16 | u16 | i32 | u32

def Narrow.bits : Narrow → Nat
  | .i8 | .u8 => 8
  | .i16 | .u16 => 16
  | .i32 | .u32 => 32

def Narrow.signed : Narrow → Bool
  | .i8 | .i16 | .i32 => true
  | _ => false

def Narrow.low (k : Narrow) (x : Word) : Word :=
  let raw := x.toNat % 2^k.bits
  let high := if k.signed ∧ 2^(k.bits-1) ≤ raw then 2^64 - 2^k.bits else 0
  BitVec.ofNat 64 (raw + high)

def shiftLimit : Option Narrow → Nat
  | none => 64
  | some k => k.bits

@[simp] theorem fullShiftLimit : shiftLimit none = 64 := rfl

theorem shiftLimitBound (k : Option Narrow) : shiftLimit k ≤ 64 := by
  cases k with
  | none => decide
  | some k => cases k <;> decide

abbrev Bindings (α : Type) := Nat → Option α

def update (env : Bindings α) (id : Nat) (value : α) : Bindings α :=
  fun k => if k = id then some value else env k

def raised (slots : Bindings Nat) : Bindings Nat :=
  fun k => (slots k).map Nat.succ

inductive Format where
  | i64 | u64 | narrow (k : Narrow)

def Format.signed : Format → Bool
  | .i64 => true
  | .narrow k => k.signed
  | .u64 => false

def Format.bits : Format → Nat
  | .narrow k => k.bits
  | _ => 64

def Format.read (t : Format) (v : Word) : Int :=
  if t.signed then v.toInt else v.toNat

def Format.limit (t : Format) : Nat := if t.signed then 2^(t.bits-1) else 2^t.bits
def Format.min (t : Format) : Int := if t.signed then -(t.limit : Int) else 0

-- Keep guard evaluation in Nat. Reducing Int comparisons against wide
-- literal bounds can exhaust kernel recursion on symbolic byte inputs.
def Format.cast (s t : Format) (x : Word) : Option Word :=
  if s.signed ∧ 2^63 ≤ x.toNat then
    if t.signed ∧ 2^64 - x.toNat ≤ t.limit then some x else none
  else if x.toNat < t.limit then some x else none

theorem Format.castSpec (s t : Format) (x : Word) :
    s.cast t x = if t.min ≤ s.read x ∧ s.read x < t.limit then some x else none := by
  have bound := x.isLt
  cases sh : s.signed <;> cases th : t.signed
  all_goals simp [Format.read, Format.cast, Format.min, sh, th, BitVec.toInt_eq_toNat_cond]
  all_goals (repeat' split) <;> first | rfl | omega

def Format.low (x : Word) : Format → Word
  | .narrow k => k.low x
  | _ => x

-- Abstract the width once so the arithmetic checks do not split into
-- separate copies for each source, target and sign combination.
private theorem Narrow.bounds (k : Narrow) :
    0 < 2^(k.bits-1) ∧ 2^k.bits = 2 * 2^(k.bits-1) ∧
    2^k.bits ≤ 2^63 ∧ 2^64 % 2^k.bits = 0 := by
  cases k <;> decide

theorem Narrow.range (k : Narrow) (x : Word) :
    (Format.narrow k).min ≤ (k.low x).toInt ∧ (k.low x).toInt < (Format.narrow k).limit := by
  obtain ⟨pos, twice, small, _⟩ := k.bounds
  have raw := Nat.mod_lt x.toNat (show 0 < 2^k.bits by omega)
  cases s : k.signed <;> simp [Format.min, Format.limit, Format.signed, Format.bits, s,
    Narrow.low, BitVec.toInt_eq_toNat_cond]
  all_goals (repeat' split) <;> omega

theorem Narrow.inRange (k : Narrow) (x : Word) :
    k.low x = x ↔ (Format.narrow k).min ≤ x.toInt ∧ x.toInt < (Format.narrow k).limit := by
  constructor
  · intro h
    simpa only [h] using k.range x
  intro within
  obtain ⟨pos, twice, small, divides⟩ := k.bounds
  have bound := x.isLt
  have signed := BitVec.toInt_eq_toNat_cond x
  apply BitVec.eq_of_toNat_eq
  unfold Narrow.low
  rw [BitVec.toNat_ofNat]
  cases s : k.signed <;> simp [Format.min, Format.limit, Format.signed, Format.bits, s] at within
  · have fits : x.toNat < 2^k.bits := by split at signed <;> omega
    simp [s, Nat.mod_eq_of_lt fits, Nat.mod_eq_of_lt bound]
  · split at signed
    · have fits : x.toNat < 2^k.bits := by omega
      have below : x.toNat < 2^(k.bits-1) := by omega
      simp [s, Nat.mod_eq_of_lt fits, Nat.mod_eq_of_lt bound, Nat.not_le.mpr below]
    · -- Add one narrow modulus before subtracting the full one, in Nat.
      let low := x.toNat + 2^k.bits - 2^64
      have fits : low < 2^k.bits := by unfold low; omega
      have hi : 2^(k.bits-1) ≤ low := by unfold low; omega
      have eq : x.toNat + 2^k.bits = low + 2^64 := by unfold low; omega
      have rem := congrArg (fun n => n % 2^k.bits) eq
      simp only [Nat.add_mod_right] at rem
      rw [Nat.add_mod, divides, Nat.add_zero, Nat.mod_mod, Nat.mod_eq_of_lt fits] at rem
      have sum : low + (2^64 - 2^k.bits) = x.toNat := by omega
      simp [s, rem, hi, sum, Nat.mod_eq_of_lt bound]

-- A sign change cannot preserve a top-bit-set carrier. Other cases need an exact round trip.
theorem Format.castTest (s t : Format) (x : Word) :
    s.cast t x = if s.signed != t.signed ∧ x.toInt < 0 then none else
      if t.low x = x then some x else none := by
  have same : (t.min ≤ s.read x ∧ s.read x < t.limit) ↔
      (¬(s.signed != t.signed ∧ x.toInt < 0) ∧ t.low x = x) := by
    have bound := x.isLt
    have signed := BitVec.toInt_eq_toNat_cond x
    cases t
    case narrow k =>
      rw [Format.low, k.inRange]
      obtain ⟨_, twice, small, _⟩ := k.bounds
      cases sh : s.signed <;> cases th : k.signed <;>
        simp only [Format.read, sh] <;>
        simp [Format.min, Format.limit, Format.signed, Format.bits, th] <;>
        split at signed <;> omega
    all_goals cases sh : s.signed <;>
      simp only [Format.read, sh] <;>
      simp [Format.min, Format.limit, Format.signed, Format.bits, Format.low] <;>
      split at signed <;> omega
  simp only [Format.castSpec, same]
  split <;> split <;> simp_all

theorem Narrow.widen (k : Narrow) (x : Word) :
    Format.cast (.narrow k) .i64 (k.low x) = some (k.low x) := by
  have bound := k.range x
  rw [Format.castTest]
  cases h : k.signed
  · simp [Format.min, Format.signed, h] at bound
    simp [Format.signed, h, Format.low, bound.1]
  · simp [Format.signed, h, Format.low]

def Narrow.remainder (k : Narrow) (x y : Int) : Option Word :=
  if y = 0 then none else
    let q := x.tdiv y
    let t := Format.narrow k
    if t.min ≤ q ∧ q < t.limit then some (BitVec.ofInt 64 (x.tmod y)) else none

inductive Op where
  | arith (op : Bin)
  | unsigned (op : Bin)
  | shift (op : Shift) (k : Option Narrow := none)
  | div (op : Division)
  | udiv (op : Division)
  | nrem (k : Narrow)
  | logic (op : Logic)
  | cmp (cc : CC)
  | ucmp (cc : UCC)

def Op.eval (x y : Word) : Op → Option Word
  | .div op => op.eval x.toInt y.toInt
  | .nrem k => k.remainder x.toInt y.toInt
  | .udiv op => op.unsigned x.toNat y.toNat
  | .shift op k => if y.toNat < shiftLimit k then some (op.eval x y.toNat) else none
  | .logic op => some (BitVec.ofNat 64 (op.eval x.toNat y.toNat))
  | .arith op => checked (op.math x.toInt y.toInt)
  | .unsigned op => op.unsigned x.toNat y.toNat
  | .cmp cc => some (if cc.eval x.toInt y.toInt then 1 else 0)
  | .ucmp cc => some (if cc.eval x.toNat y.toNat then 1 else 0)

inductive Unary where
  | low (k : Narrow)
  | cast (src dst : Format)

def Unary.eval (x : Word) : Unary → Option Word
  | .low k => some (k.low x)
  | .cast src dst => src.cast dst x

inductive Expr where
  | var (id : Nat)
  | arg (reg : Arg)
  | result
  | lit (value : Word)
  | unary (op : Unary) (arg : Expr)
  | bin (op : Op) (left right : Expr)
  | choose (cond yes no : Expr)

def eval (a : Inputs) (result : Word) (expr : Expr) (env : Bindings Word := fun _ => none) :
    Option Word :=
  match expr with
  | .var id => env id
  | .arg r => some (a r)
  | .result => some result
  | .lit n => some n
  | .choose c yes no => do
    let v ← eval a result c env
    if v.toInt = 0 then eval a result no env else eval a result yes env
  | .unary op arg => (eval a result arg env).bind fun x => op.eval x
  | .bin op l r => do
    let x ← eval a result l env
    let y ← eval a result r env
    op.eval x y

inductive Inst where
  | readStack (offset : Nat) | writeStack (offset : Nat) | popRight | dropStack
  | zeroRight | testRight | jnzFar (bytes : Nat)
  | loadArg (reg : Arg)
  | extend (k : Narrow)
  | movabs (value : Word)
  | push | pop | saveRight
  | pushDX | cqo | idiv | swapDX | zeroDX | div | mul | popDX
  | cmpCount (limit : Nat) | jb | pushCX | setCX | shift (op : Shift) | popCX
  | alu (op : Bin)
  | logic (op : Logic)
  | cmp | one | cmov (cc : CC) | cmovu (cc : UCC)
  | jno | jae | je | jns | ud2
  | saveResult | readResult | test | jnz
  | jz (bytes : Nat) | jump (bytes : Nat)
  | ret

def Inst.width : Inst → Nat
  | .push | .pop | .ret | .pushCX | .popCX | .pushDX | .popDX => 1
  | .popRight | .jb | .jno | .jae | .je | .jns | .jnz | .ud2 | .cqo | .zeroDX | .swapDX => 2
  | .extend .u32 => 2
  | .extend .u8 | .extend .u16 | .extend .i32 => 3
  | .extend .i8 | .extend .i16 => 4
  | .loadArg _ | .saveRight | .saveResult | .readResult | .setCX | .logic _
  | .cmp | .test | .testRight | .alu .add | .alu .sub | .shift _ | .idiv | .div | .mul => 3
  | .alu .mul | .cmpCount _ | .cmov _ | .cmovu _ => 4
  | .jump _ | .dropStack => 5
  | .one | .zeroRight | .jz _ | .jnzFar _ => 6
  | .readStack _ | .writeStack _ => 8
  | .movabs _ => 10

def span : List Inst → Nat
  | [] => 0
  | i :: rest => i.width + span rest

def Format.checkCode : Format → List Inst
  | .narrow k => [.saveRight, .extend k, .cmp, .je, .ud2]
  | _ => []

def Unary.code : Unary → List Inst
  | .low k => [.extend k]
  | .cast src dst =>
    if src.signed != dst.signed then .test :: .jns :: .ud2 :: dst.checkCode
    else dst.checkCode

def Bin.unsignedCode : Bin → List Inst
  | .mul => [.pushDX, .mul, .popDX]
  | op => [.alu op]

def Op.code : Op → List Inst
  | .nrem k => [.pushDX, .cqo, .idiv] ++ (Format.narrow k).checkCode ++ [.swapDX, .popDX]
  | .div .quot => [.pushDX, .cqo, .idiv, .popDX]
  | .div .rem => [.pushDX, .cqo, .idiv, .loadArg .rdx, .popDX]
  | .udiv .quot => [.pushDX, .zeroDX, .div, .popDX]
  | .udiv .rem => [.pushDX, .zeroDX, .div, .loadArg .rdx, .popDX]
  | .shift op k => [.cmpCount (shiftLimit k), .jb, .ud2, .pushCX, .setCX, .shift op, .popCX]
  | .logic op => [.logic op]
  | .arith op => [.alu op, .jno, .ud2]
  | .unsigned op => op.unsignedCode ++ [.jae, .ud2]
  | .cmp cc => [.cmp, .movabs 0, .one, .cmov cc]
  | .ucmp cc => [.cmp, .movabs 0, .one, .cmovu cc]

def branch (yes no : List Inst) : List Inst :=
  let first := yes ++ [.jump (span no)]
  .test :: .jz (span first) :: (first ++ no)

def lower (expr : Expr) (slots : Bindings Nat := fun _ => none) : List Inst :=
  match expr with
  | .var id =>
    match slots id with
    | none => [.ud2]
    | some pos => [.readStack (8 * pos)]
  | .arg r => [.loadArg r]
  | .result => [.readResult]
  | .lit n => [.movabs n]
  | .unary op arg => lower arg slots ++ op.code
  | .choose c yes no => lower c slots ++ branch (lower yes slots) (lower no slots)
  | .bin op l r =>
    lower l slots ++ [.push] ++ lower r (raised slots) ++ (.saveRight :: .pop :: op.code)

def littleEndian (bytes : List Nat) : Word :=
  BitVec.ofNat 64 (bytes.foldr (fun b n => b + 256 * n) 0)

abbrev Decoded (bytes : List Nat) := {code : List Inst // span code = bytes.length}

def prepend (bytes tail : List Nat) (i : Inst) (exact : bytes.length = tail.length + i.width)
    (rest : Option (Decoded tail)) : Option (Decoded bytes) :=
  rest.map fun next => ⟨i :: next.val, by
    rw [span, next.property, exact, Nat.add_comm]⟩

def displacement (a b c d : Nat) : Nat := a + 256 * (b + 256 * (c + 256 * d))

def decodeSized : (bytes : List Nat) → Option (Decoded bytes)
  | [] => some ⟨[], rfl⟩
  | 72 :: 184 :: a :: b :: c :: d :: e :: f :: g :: h :: t => prepend _ t (.movabs (littleEndian [a,b,c,d,e,f,g,h])) rfl (decodeSized t)
  | 72 :: 15 :: 190 :: 192 :: t => prepend _ t (.extend .i8) rfl (decodeSized t)
  | 72 :: 15 :: 191 :: 192 :: t => prepend _ t (.extend .i16) rfl (decodeSized t)
  | 72 :: 99 :: 192 :: t => prepend _ t (.extend .i32) rfl (decodeSized t)
  | 137 :: 192 :: t => prepend _ t (.extend .u32) rfl (decodeSized t)
  | 15 :: 183 :: 192 :: t => prepend _ t (.extend .u16) rfl (decodeSized t)
  | 15 :: 182 :: 192 :: t => prepend _ t (.extend .u8) rfl (decodeSized t)
  | 72 :: 137 :: 248 :: t => prepend _ t (.loadArg .rdi) rfl (decodeSized t)
  | 72 :: 137 :: 240 :: t => prepend _ t (.loadArg .rsi) rfl (decodeSized t)
  | 72 :: 137 :: 208 :: t => prepend _ t (.loadArg .rdx) rfl (decodeSized t)
  | 72 :: 137 :: 200 :: t => prepend _ t (.loadArg .rcx) rfl (decodeSized t)
  | 76 :: 137 :: 192 :: t => prepend _ t (.loadArg .r8) rfl (decodeSized t)
  | 76 :: 137 :: 200 :: t => prepend _ t (.loadArg .r9) rfl (decodeSized t)
  | 72 :: 139 :: 132 :: 36 :: a :: b :: c :: d :: t =>
    if d < 128 then prepend _ t (.readStack (displacement a b c d)) rfl (decodeSized t) else none
  | 72 :: 137 :: 132 :: 36 :: a :: b :: c :: d :: t =>
    if d < 128 then prepend _ t (.writeStack (displacement a b c d)) rfl (decodeSized t) else none
  | 72 :: 141 :: 100 :: 36 :: 8 :: t => prepend _ t .dropStack rfl (decodeSized t)
  | 65 :: 187 :: 0 :: 0 :: 0 :: 0 :: t => prepend _ t .zeroRight rfl (decodeSized t)
  | 77 :: 133 :: 219 :: t => prepend _ t .testRight rfl (decodeSized t)
  | 15 :: 133 :: a :: b :: c :: d :: t =>
    if d < 128 then prepend _ t (.jnzFar (displacement a b c d)) rfl (decodeSized t) else none
  | 65 :: 91 :: t => prepend _ t .popRight rfl (decodeSized t)
  | 80 :: t => prepend _ t .push rfl (decodeSized t)
  | 88 :: t => prepend _ t .pop rfl (decodeSized t)
  | 73 :: 137 :: 195 :: t => prepend _ t .saveRight rfl (decodeSized t)
  | 76 :: 1 :: 216 :: t => prepend _ t (.alu .add) rfl (decodeSized t)
  | 76 :: 41 :: 216 :: t => prepend _ t (.alu .sub) rfl (decodeSized t)
  | 73 :: 15 :: 175 :: 195 :: t => prepend _ t (.alu .mul) rfl (decodeSized t)
  | 82 :: t => prepend _ t .pushDX rfl (decodeSized t)
  | 72 :: 153 :: t => prepend _ t .cqo rfl (decodeSized t)
  | 73 :: 247 :: 227 :: t => prepend _ t .mul rfl (decodeSized t)
  | 49 :: 210 :: t => prepend _ t .zeroDX rfl (decodeSized t)
  | 73 :: 247 :: 243 :: t => prepend _ t .div rfl (decodeSized t)
  | 73 :: 247 :: 251 :: t => prepend _ t .idiv rfl (decodeSized t)
  | 72 :: 146 :: t => prepend _ t .swapDX rfl (decodeSized t)
  | 90 :: t => prepend _ t .popDX rfl (decodeSized t)
  | 73 :: 131 :: 251 :: 8 :: t => prepend _ t (.cmpCount 8) rfl (decodeSized t)
  | 73 :: 131 :: 251 :: 16 :: t => prepend _ t (.cmpCount 16) rfl (decodeSized t)
  | 73 :: 131 :: 251 :: 32 :: t => prepend _ t (.cmpCount 32) rfl (decodeSized t)
  | 73 :: 131 :: 251 :: 64 :: t => prepend _ t (.cmpCount 64) rfl (decodeSized t)
  | 114 :: 2 :: t => prepend _ t .jb rfl (decodeSized t)
  | 81 :: t => prepend _ t .pushCX rfl (decodeSized t)
  | 76 :: 137 :: 217 :: t => prepend _ t .setCX rfl (decodeSized t)
  | 72 :: 211 :: 224 :: t => prepend _ t (.shift .left) rfl (decodeSized t)
  | 72 :: 211 :: 232 :: t => prepend _ t (.shift .logical) rfl (decodeSized t)
  | 72 :: 211 :: 248 :: t => prepend _ t (.shift .right) rfl (decodeSized t)
  | 89 :: t => prepend _ t .popCX rfl (decodeSized t)
  | 76 :: 33 :: 216 :: t => prepend _ t (.logic .band) rfl (decodeSized t)
  | 76 :: 9 :: 216 :: t => prepend _ t (.logic .bor) rfl (decodeSized t)
  | 76 :: 49 :: 216 :: t => prepend _ t (.logic .bxor) rfl (decodeSized t)
  | 76 :: 57 :: 216 :: t => prepend _ t .cmp rfl (decodeSized t)
  | 65 :: 187 :: 1 :: 0 :: 0 :: 0 :: t => prepend _ t .one rfl (decodeSized t)
  | 73 :: 15 :: 66 :: 195 :: t => prepend _ t (.cmovu .lt) rfl (decodeSized t)
  | 73 :: 15 :: 67 :: 195 :: t => prepend _ t (.cmovu .ge) rfl (decodeSized t)
  | 73 :: 15 :: 70 :: 195 :: t => prepend _ t (.cmovu .le) rfl (decodeSized t)
  | 73 :: 15 :: 71 :: 195 :: t => prepend _ t (.cmovu .gt) rfl (decodeSized t)
  | 73 :: 15 :: 68 :: 195 :: t => prepend _ t (.cmov .eq) rfl (decodeSized t)
  | 73 :: 15 :: 69 :: 195 :: t => prepend _ t (.cmov .ne) rfl (decodeSized t)
  | 73 :: 15 :: 76 :: 195 :: t => prepend _ t (.cmov .lt) rfl (decodeSized t)
  | 73 :: 15 :: 78 :: 195 :: t => prepend _ t (.cmov .le) rfl (decodeSized t)
  | 73 :: 15 :: 79 :: 195 :: t => prepend _ t (.cmov .gt) rfl (decodeSized t)
  | 73 :: 15 :: 77 :: 195 :: t => prepend _ t (.cmov .ge) rfl (decodeSized t)
  | 73 :: 137 :: 194 :: t => prepend _ t .saveResult rfl (decodeSized t)
  | 76 :: 137 :: 208 :: t => prepend _ t .readResult rfl (decodeSized t)
  | 72 :: 133 :: 192 :: t => prepend _ t .test rfl (decodeSized t)
  | 15 :: 132 :: a :: b :: c :: d :: t =>
    if d < 128 then prepend _ t (.jz (displacement a b c d)) rfl (decodeSized t) else none
  | 233 :: a :: b :: c :: d :: t =>
    if d < 128 then prepend _ t (.jump (displacement a b c d)) rfl (decodeSized t) else none
  | 116 :: 2 :: t => prepend _ t .je rfl (decodeSized t)
  | 121 :: 2 :: t => prepend _ t .jns rfl (decodeSized t)
  | 117 :: 2 :: t => prepend _ t .jnz rfl (decodeSized t)
  | 115 :: 2 :: t => prepend _ t .jae rfl (decodeSized t)
  | 113 :: 2 :: t => prepend _ t .jno rfl (decodeSized t)
  | 15 :: 11 :: t => prepend _ t .ud2 rfl (decodeSized t)
  | 195 :: t => prepend _ t .ret rfl (decodeSized t)
  | _ => none

def decode (text : List Nat) : Option (List Inst) :=
  if text.all (· < 256) then (decodeSized text).map Subtype.val else none

structure CPU where
  args : Inputs
  rax : Word
  r10 : Word
  r11 : Word
  flags : Flags
  stack : List Word
  skip : Nat

inductive Stop where
  | invalid
  | trap
  | returned (value returnAddress : Word) (stack : List Word)

def Narrow.machine (k : Narrow) (x : Word) : Word :=
  let low := x.setWidth k.bits
  if k.signed then low.signExtend 64 else low.zeroExtend 64

theorem Narrow.extendCorrect (k : Narrow) (x : Word) : k.machine x = k.low x := by
  apply BitVec.eq_of_toNat_eq
  have small : x.toNat % 2^k.bits < 2^k.bits := Nat.mod_lt _ (Nat.two_pow_pos _)
  have bound : 2^k.bits ≤ (2^64 : Nat) := by cases k <;> decide
  cases signed : k.signed <;> simp [Narrow.machine, Narrow.low, signed, BitVec.toNat_signExtend,
    BitVec.msb_eq_decide, BitVec.toNat_setWidth]
  split <;> omega

def Logic.machine (x y : Word) : Logic → Word
  | .band => x &&& y
  | .bor => x ||| y
  | .bxor => x ^^^ y

def Shift.machine (x : Word) (n : Nat) : Shift → Word
  | .left => x <<< (n % 64)
  | .right => x.sshiftRight (n % 64)
  | .logical => x >>> (n % 64)

def setCX (args : Inputs) (v : Word) : Inputs
  | .rcx => v
  | r => args r

theorem restoreCX (args : Inputs) (v : Word) :
    setCX (setCX args v) (args .rcx) = args := by
  funext r
  cases r <;> rfl

def countFlags (n : Word) (limit : Nat) : Flags :=
  {flagsAfter (n - BitVec.ofNat 64 limit) (n.toInt - limit) with carry := decide (n.toNat < limit)}

theorem divisionFits (x y : Word) (nz : y.toInt ≠ 0) :
    let q := x.toInt.tdiv y.toInt
    (-2^63 ≤ q ∧ q < 2^63) ↔ ¬ (x.toInt = -2^63 ∧ y.toInt = -1) := by
  have lo := BitVec.le_toInt x
  have hi := BitVec.toInt_lt (x := x)
  by_cases one : y.toInt = 1
  · simp [one]; omega
  by_cases neg : y.toInt = -1
  · simp [neg, Int.tdiv_neg]; omega
  have many : 2 ≤ y.toInt.natAbs := by omega
  have small : (x.toInt.tdiv y.toInt).natAbs < 2^63 := by
    rw [Int.natAbs_tdiv]
    apply Nat.lt_of_le_of_lt (Nat.div_le_div_left many (by decide))
    omega
  omega

def high (x : Word) : Word := if x.toInt < 0 then -1 else 0

theorem signExtend (x : Word) :
    (high x).toInt * 2^64 + x.toNat = x.toInt := by
  have upper := x.isLt
  have zero : (0 : Word).toInt = 0 := by decide
  have neg : (-1 : Word).toInt = -1 := by decide
  simp only [high, BitVec.toInt_eq_toNat_cond (x := x)]
  split <;> split <;> simp only [neg, zero] <;> omega

def setDX (args : Inputs) (v : Word) : Inputs
  | .rdx => v
  | r => args r

theorem restoreDX (args : Inputs) (v w : Word) :
    setDX (setDX (setDX args v) w) (args .rdx) = args := by
  funext r
  cases r <;> rfl

def divide (s : CPU) : Except Stop CPU :=
  let n := (s.args .rdx).toInt * 2^64 + s.rax.toNat
  let d := s.r11.toInt
  if d = 0 then .error .trap else
    match checked (n.tdiv d) with
    | none => .error .trap
    | some q => .ok {s with rax := q, args := setDX s.args (BitVec.ofInt 64 (n.tmod d))}

def unsignedDivide (s : CPU) : Except Stop CPU :=
  let n := (s.args .rdx).toNat * 2^64 + s.rax.toNat
  let d := s.r11.toNat
  if d = 0 then .error .trap else
    if n / d < 2^64 then
      .ok {s with rax := BitVec.ofNat 64 (n / d), args := setDX s.args (BitVec.ofNat 64 (n % d))}
    else .error .trap

def perform (s : CPU) : Inst → Except Stop CPU
    | .extend k => .ok {s with rax := k.machine s.rax}
    | .loadArg r => .ok {s with rax := s.args r}
    | .movabs n => .ok {s with rax := n}
    | .readStack offset =>
      if offset % 8 ≠ 0 then .error .invalid else
        match s.stack[offset / 8]? with
        | none => .error .invalid
        | some v => .ok {s with rax := v}
    | .writeStack offset =>
      if offset % 8 = 0 ∧ offset / 8 < s.stack.length then
        .ok {s with stack := s.stack.set (offset / 8) s.rax}
      else .error .invalid
    | .dropStack =>
      match s.stack with
      | [] => .error .invalid
      | _ :: rest => .ok {s with stack := rest}
    | .zeroRight => .ok {s with r11 := 0}
    | .testRight => .ok {s with flags := flagsAfter s.r11 s.r11.toInt}
    | .jnzFar n => .ok {s with skip := if s.flags.zero then 0 else n}
    | .popRight =>
      match s.stack with
      | [] => .error .invalid
      | v :: rest => .ok {s with r11 := v, stack := rest}
    | .push => .ok {s with stack := s.rax :: s.stack}
    | .pop =>
      match s.stack with
      | [] => .error .invalid
      | v :: rest => .ok {s with rax := v, stack := rest}
    | .saveRight => .ok {s with r11 := s.rax}
    | .pushDX => .ok {s with stack := s.args .rdx :: s.stack}
    | .cqo => .ok {s with args := setDX s.args (high s.rax)}
    | .idiv => divide s
    | .swapDX => .ok {s with rax := s.args .rdx, args := setDX s.args s.rax}
    | .zeroDX => .ok {s with args := setDX s.args 0, flags := flagsAfter 0 0}
    | .div => unsignedDivide s
    | .mul => .ok {s with rax := s.rax * s.r11, args := setDX s.args (productHigh s.rax s.r11),
                          flags := Bin.unsignedFlags s.rax s.r11 .mul}
    | .popDX =>
      match s.stack with
      | [] => .error .invalid
      | v :: rest => .ok {s with args := setDX s.args v, stack := rest}
    | .cmpCount limit => .ok {s with flags := countFlags s.r11 limit}
    | .jb => .ok {s with skip := if s.flags.carry then 2 else 0}
    | .pushCX => .ok {s with stack := s.args .rcx :: s.stack}
    | .setCX => .ok {s with args := setCX s.args s.r11}
    | .shift op => .ok {s with rax := op.machine s.rax (s.args .rcx).toNat}
    | .popCX =>
      match s.stack with
      | [] => .error .invalid
      | v :: rest => .ok {s with args := setCX s.args v, stack := rest}
    | .logic op =>
      let result := op.machine s.rax s.r11
      .ok {s with rax := result, flags := flagsAfter result result.toInt}
    | .alu op =>
      .ok {s with rax := op.machine s.rax s.r11, flags := op.flags s.rax s.r11}
    | .cmp => .ok {s with flags := subtractFlags s.rax s.r11}
    | .one => .ok {s with r11 := 1}
    | .cmov c => .ok {s with rax := if c.holds s.flags then s.r11 else s.rax}
    | .cmovu c => .ok {s with rax := if c.holds s.flags then s.r11 else s.rax}
    | .saveResult => .ok {s with r10 := s.rax}
    | .readResult => .ok {s with rax := s.r10}
    | .test => .ok {s with flags := flagsAfter s.rax s.rax.toInt}
    | .je => .ok {s with skip := if s.flags.zero then 2 else 0}
    | .jns => .ok {s with skip := if s.flags.sign then 0 else 2}
    | .jnz => .ok {s with skip := if s.flags.zero then 0 else 2}
    | .jae => .ok {s with skip := if s.flags.carry then 0 else 2}
    | .jno => .ok {s with skip := if s.flags.overflow then 0 else 2}
    | .jz n => .ok {s with skip := if s.flags.zero then n else 0}
    | .jump n => .ok {s with skip := n}
    | .ud2 => .error .trap
    | .ret =>
      match s.stack with
      | [] => .error .invalid
      | ra :: rest => .error (.returned s.rax ra rest)

def step (s : CPU) (i : Inst) : Except Stop CPU :=
  if s.skip = 0 then perform s i
  else if i.width ≤ s.skip then .ok {s with skip := s.skip - i.width}
  else .error .invalid

def run : List Inst → CPU → Except Stop CPU
  | [], s => .ok s
  | i :: is, s =>
    match step s i with
    | .ok next => run is next
    | .error stop => .error stop

def execute (text : List Nat) (s : CPU) : Stop :=
  match decode text with
  | none => .invalid
  | some code =>
    match run code s with
    | .ok _ => .invalid
    | .error reason => reason

def observation (value : Option Word) (ra : Word) (stack : List Word) : Stop :=
  match value with
  | none => .trap
  | some v => .returned v ra stack

theorem sequence (i j : List Inst) (s : CPU) :
    run (i ++ j) s = match run i s with
      | .ok t => run j t
      | .error e => .error e := by
  induction i generalizing s with
  | nil => rfl
  | cons m ms ih =>
    simp only [List.cons_append, run]
    cases step s m with
    | ok t => exact ih t
    | error => rfl

private theorem Inst.widthPositive (i : Inst) : 0 < i.width := by
  cases i <;> first
    | exact Nat.succ_pos _
    | rename_i k; cases k <;> exact Nat.succ_pos _

theorem skippingPast (code : List Inst) (s : CPU) (past : Nat) :
    run code {s with skip := span code + past} = .ok {s with skip := past} := by
  induction code with
  | nil => simp [run, span]
  | cons i rest ih =>
    have pos := i.widthPositive
    have nz : i.width + (span rest + past) ≠ 0 := by omega
    simp only [span, Nat.add_assoc, run, step, if_neg nz, if_pos (Nat.le_add_right _ _),
      Nat.add_sub_cancel_left, ih]

theorem skipping (code : List Inst) (s : CPU) :
    run code {s with skip := span code} = .ok {s with skip := 0} :=
  skippingPast code s 0

theorem wrapped (op : Bin) (x y : Word) :
    BitVec.ofInt 64 (op.math x.toInt y.toInt) = op.machine x y := by
  have h : (BitVec.ofInt 64 (op.math x.toInt y.toInt)).toInt = (op.machine x y).toInt := by
    cases op <;> simp only [Bin.math, Bin.machine, BitVec.toInt_ofInt, BitVec.toInt_add,
      BitVec.toInt_sub, BitVec.toInt_mul]
  simpa only [BitVec.ofInt_toInt] using congrArg (BitVec.ofInt 64) h

theorem signFits (z : Int) :
    (BitVec.ofInt 64 z).toInt = z ↔ -2^63 ≤ z ∧ z < 2^63 := by
  constructor
  · intro hz
    have lo := BitVec.le_toInt (BitVec.ofInt 64 z)
    have hi := BitVec.toInt_lt (x := BitVec.ofInt 64 z)
    rw [hz] at lo hi
    exact ⟨lo, hi⟩
  · intro h
    exact BitVec.toInt_ofInt_eq_self (by decide) h.1 h.2

def Computed (s : CPU) (value : Option Word) (out : Except Stop CPU) : Prop :=
  match value with
  | none => out = .error .trap
  | some v => ∃ scratch flags, out = .ok {s with rax := v, r11 := scratch, flags := flags, skip := 0}

theorem checkFormat (t : Format) (s : CPU) (ready : s.skip = 0) :
    Computed s (if t.low s.rax = s.rax then some s.rax else none) (run t.checkCode s) := by
  cases t with
  | i64 | u64 =>
    simp only [Format.low, if_true]
    exact ⟨s.r11, s.flags, by simp [Format.checkCode, run, ← ready]⟩
  | narrow k =>
    have flag : (subtractFlags (k.low s.rax) s.rax).zero = decide (k.low s.rax = s.rax) := by
      change CC.holds _ .eq = _
      rw [signedComparison]
      simp [CC.eval, BitVec.toInt_inj]
    rw [Format.low]
    split
    · rename_i same
      rw [same] at flag
      exact ⟨s.rax, subtractFlags s.rax s.rax, by
        simp [Format.checkCode, run, step, ready, perform, Narrow.extendCorrect, flag, same,
          Inst.width]⟩
    · rename_i bad
      simp [Format.checkCode, run, step, ready, perform, Narrow.extendCorrect, flag, bad, Computed]

theorem unaryCorrect (op : Unary) (s : CPU) (ready : s.skip = 0) :
    Computed s (op.eval s.rax) (run op.code s) := by
  cases op with
  | low k =>
    exact ⟨s.r11, s.flags, by simp [Unary.code, run, step, perform, ready, Narrow.extendCorrect]⟩
  | cast src dst =>
    rw [Unary.eval, Format.castTest, Unary.code]
    by_cases changed : src.signed != dst.signed
    · by_cases neg : s.rax.toInt < 0
      · simp [changed, neg, Computed, run, step, perform, ready, flagsAfter]
      · have flag : (flagsAfter s.rax s.rax.toInt).sign = false := decide_eq_false neg
        simp only [changed, neg, and_false, if_false, if_true, run, step, ready, perform, flag,
          Bool.false_eq_true, Inst.width, Nat.le_refl, Nat.sub_self]
        exact checkFormat dst {s with flags := flagsAfter s.rax s.rax.toInt, skip := 0} rfl
    · simpa [changed] using checkFormat dst s ready

theorem arithmetic (op : Bin) (s : CPU) (ready : s.skip = 0) :
    Computed s (checked (op.math s.rax.toInt s.r11.toInt)) (run [.alu op, .jno, .ud2] s) := by
  have same := signFits (op.math s.rax.toInt s.r11.toInt)
  rw [wrapped] at same
  unfold checked
  split
  · rename_i h
    have fits := same.mpr h
    rw [wrapped]
    exact ⟨s.r11, op.flags s.rax s.r11,
        by simp [run, step, perform, ready, Inst.width, Bin.flags, flagsAfter, fits]⟩
  · rename_i h
    have over := mt same.mp h
    simp [Computed, run, step, perform, ready, Inst.width, Bin.flags, flagsAfter, over]

theorem productFits (x y : Word) : productHigh x y = 0 ↔ x.toNat * y.toNat < 2^64 := by
  have fits : x.toNat * y.toNat / 2^64 < 2^64 :=
    (Nat.div_lt_iff_lt_mul (by decide)).mpr (Nat.mul_lt_mul_of_lt_of_lt x.isLt y.isLt)
  have value : (productHigh x y).toNat = x.toNat * y.toNat / 2^64 := Nat.mod_eq_of_lt fits
  constructor
  · intro h
    rw [h] at value
    have div : x.toNat * y.toNat / 2^64 < 1 := by rw [← value]; decide
    simpa using (Nat.div_lt_iff_lt_mul (by decide)).mp div
  · intro h
    apply BitVec.eq_of_toNat_eq
    rw [value, Nat.div_eq_of_lt h]
    rfl

theorem unsignedResult (op : Bin) (x y : Word) :
    op.unsigned x.toNat y.toNat =
      if (op.unsignedFlags x y).carry then none else some (op.machine x y) := by
  cases op with
  | add =>
    have same : BitVec.ofNat 64 (x.toNat + y.toNat) = x+y := by
      apply BitVec.eq_of_toNat_eq
      rw [BitVec.toNat_add, BitVec.toNat_ofNat]
    simp only [Bin.unsigned, Bin.unsignedFlags, Bin.flags, Bin.machine, same, decide_eq_true_eq]
    split <;> split <;> first | rfl | omega
  | sub =>
    simp only [Bin.unsigned, Bin.unsignedFlags, Bin.flags, Bin.machine, decide_eq_true_eq]
    split
    · rename_i h
      rw [if_neg (Nat.not_lt.mpr h)]
      congr 1
      apply BitVec.eq_of_toNat_eq
      rw [BitVec.toNat_sub_of_le h, BitVec.toNat_ofNat, Nat.mod_eq_of_lt
        (Nat.lt_of_le_of_lt (Nat.sub_le _ _) x.isLt)]
    · rename_i h
      rw [if_pos (Nat.lt_of_not_ge h)]
  | mul =>
    have same : BitVec.ofNat 64 (x.toNat * y.toNat) = x*y := by
      apply BitVec.eq_of_toNat_eq
      rw [BitVec.toNat_mul, BitVec.toNat_ofNat]
    simp only [Bin.unsigned, Bin.unsignedFlags, Bin.machine, same, decide_eq_true_eq,
      ne_eq, productFits, ite_not]

theorem unsignedArithmetic (op : Bin) (s : CPU) (ready : s.skip = 0) :
    Computed s (op.unsigned s.rax.toNat s.r11.toNat)
      (run (op.unsignedCode ++ [.jae, .ud2]) s) := by
  have restore (v : Word) : setDX (setDX s.args v) (s.args .rdx) = s.args := by
    funext r
    cases r <;> rfl
  have done : run op.unsignedCode s = .ok {s with
      rax := op.machine s.rax s.r11, flags := op.unsignedFlags s.rax s.r11} := by
    cases op <;> simp [Bin.unsignedCode, Bin.machine, Bin.unsignedFlags, run, step, perform, ready,
      restore]
  rw [sequence, done, unsignedResult]
  cases carry : (op.unsignedFlags s.rax s.r11).carry with
  | true => simp [Computed, run, step, perform, ready, carry]
  | false =>
    exact ⟨s.r11, op.unsignedFlags s.rax s.r11, by
      simp [run, step, perform, ready, carry, Inst.width]⟩

theorem shiftCorrect (op : Shift) (x : Word) (n : Nat) (valid : n < 64) :
    op.machine x n = op.eval x n := by
  cases op with
  | left =>
    apply BitVec.eq_of_toNat_eq
    simp [Shift.machine, Shift.eval, Nat.mod_eq_of_lt valid]
  | right =>
    simp [Shift.machine, Shift.eval, Nat.mod_eq_of_lt valid, BitVec.sshiftRight_eq]
  | logical =>
    have bounded : x.toNat >>> n < 2^64 := by
      rw [← BitVec.toNat_ushiftRight]
      exact BitVec.isLt _
    apply BitVec.eq_of_toNat_eq
    simp [Shift.machine, Shift.eval, Nat.mod_eq_of_lt valid, Nat.mod_eq_of_lt bounded]

-- IDIV may succeed in 64 bits even when the quotient does not fit the
-- source format. Validate RAX while RDX still holds the remainder.
theorem narrowRemainder (k : Narrow) (s : CPU) (ready : s.skip = 0) :
    Computed s (Op.eval s.rax s.r11 (.nrem k)) (run (Op.code (.nrem k)) s) := by
  let q := s.rax.toInt.tdiv s.r11.toInt
  let r := BitVec.ofInt 64 (s.rax.toInt.tmod s.r11.toInt)
  let t := Format.narrow k
  have dx : ∀ a v, setDX a v .rdx = v := by intros; rfl
  rw [Op.eval, Narrow.remainder, Op.code, List.append_assoc, sequence]
  by_cases nz : s.r11.toInt = 0
  · simp [nz, Computed, run, step, perform, divide, ready]
  rw [if_neg nz]
  by_cases wide : -2^63 ≤ q ∧ q < 2^63
  · let mid := {s with
        rax := BitVec.ofInt 64 q
        stack := s.args .rdx :: s.stack
        args := setDX (setDX s.args (high s.rax)) r
        skip := 0}
    have first : run [.pushDX, .cqo, .idiv] s = .ok mid := by
      simp only [run, step, perform, divide, checked, ready, dx, signExtend, if_true,
        if_neg nz]
      rw [if_pos wide]
    have valid := checkFormat (.narrow k) mid rfl
    have guard := k.inRange (BitVec.ofInt 64 q)
    rw [(signFits q).mpr wide] at guard
    change Computed mid (if k.low mid.rax = mid.rax then some mid.rax else none) _ at valid
    simp only [first, sequence]
    by_cases fits : t.min ≤ q ∧ q < t.limit
    · rw [if_pos (guard.mpr fits)] at valid
      rw [if_pos fits]
      obtain ⟨scratch, flags, ok⟩ := valid
      have restore (a : Inputs) (v w z : Word) :
          setDX (setDX (setDX (setDX a v) w) z) (a .rdx) = a := by
        funext reg
        cases reg <;> rfl
      rw [ok]
      exact ⟨scratch, flags, by simp only [run, mid, step, perform, if_true, dx, restore, r]⟩
    · rw [if_neg (mt guard.mp fits)] at valid
      rw [if_neg fits]
      simp only [Computed] at valid
      simp only [valid, Computed]
  · have bound : -2^63 ≤ t.min ∧ (t.limit : Int) ≤ 2^63 := by
      dsimp [t]
      cases k <;> decide
    have bad : ¬ (t.min ≤ q ∧ q < t.limit) := by omega
    rw [if_neg bad]
    simp only [Computed, run, step, perform, divide, checked, ready, dx, signExtend, if_true,
      if_neg nz]
    rw [if_neg wide]

theorem operation (op : Op) (s : CPU) (ready : s.skip = 0) :
    Computed s (op.eval s.rax s.r11) (run op.code s) := by
  cases op with
  | arith op => exact arithmetic op s ready
  | unsigned op => exact unsignedArithmetic op s ready
  | nrem k => exact narrowRemainder k s ready
  | udiv op =>
    have dx : ∀ a v, setDX a v .rdx = v := by intros; rfl
    have fits : s.rax.toNat / s.r11.toNat < 2^64 :=
      Nat.lt_of_le_of_lt (Nat.div_le_self ..) s.rax.isLt
    have zero : (0 : Word).toNat = 0 := rfl
    by_cases bad : s.r11.toNat = 0
    · cases op <;> simp [Op.eval, Division.unsigned, Op.code, Computed, run, step,
        perform, unsignedDivide, ready, bad]
    · cases op <;> simp only [Op.eval, Division.unsigned, Op.code, Computed, run, step,
        perform, unsignedDivide, ready, dx, if_neg bad, if_pos fits, zero, Nat.zero_mul,
        Nat.zero_add, restoreDX, if_true] <;> exact ⟨s.r11, flagsAfter 0 0, rfl⟩
  | div op =>
    have dx : ∀ a v, setDX a v .rdx = v := by intros; rfl
    by_cases nz : s.r11.toInt = 0
    · cases op <;> simp [Op.eval, Division.eval, Op.code, Computed, run, step,
        perform, divide, ready, nz]
    have fits := divisionFits s.rax s.r11 nz
    by_cases over : s.rax.toInt = -2^63 ∧ s.r11.toInt = -1
    · have trap := mt fits.mp (fun h => h over)
      have bad := Or.inr (a := s.r11.toInt = 0) over
      cases op <;> simp only [Op.eval, Division.eval, Op.code, Computed, run, step,
        perform, divide, ready, dx, signExtend, if_neg nz, if_pos bad, checked, if_neg trap,
        if_true]
    · have ok := fits.mpr over
      have good : ¬ (s.r11.toInt = 0 ∨ (s.rax.toInt = -2^63 ∧ s.r11.toInt = -1)) :=
        fun h => h.elim nz over
      cases op <;> simp only [Op.eval, Division.eval, Op.code, Computed, run, step,
        perform, divide, ready, dx, signExtend, if_neg nz, if_neg good, checked, if_pos ok,
        restoreDX, if_true] <;> exact ⟨s.r11, s.flags, rfl⟩
  | shift op k =>
    rw [Op.eval]
    split
    · rename_i valid
      have rcx : setCX s.args s.r11 .rcx = s.r11 := rfl
      have ok := Nat.lt_of_lt_of_le valid (shiftLimitBound k)
      exact ⟨s.r11, countFlags s.r11 (shiftLimit k), by
        simp [Op.code, run, step, perform, ready, Inst.width, countFlags, valid, rcx, restoreCX,
          shiftCorrect op _ _ ok]⟩
    · rename_i bad
      simp [Op.code, Computed, run, step, perform, ready, Inst.width, countFlags, bad]
  | logic op =>
    let result := op.machine s.rax s.r11
    have bits : result.toNat = op.eval s.rax.toNat s.r11.toNat := by
      cases op <;> simp [result, Logic.machine, Logic.eval]
    exact ⟨s.r11, flagsAfter result result.toInt,
      by rw [← bits]; simp [Op.code, run, step, perform, ready, result]⟩
  | cmp cc =>
    exact ⟨1, subtractFlags s.rax s.r11,
      by simp [Op.code, run, step, perform, ready, signedComparison]⟩
  | ucmp cc =>
    exact ⟨1, subtractFlags s.rax s.r11,
      by simp [Op.code, run, step, perform, ready, unsignedComparison]⟩

theorem pastElse (yes no : List Inst) (s : CPU) (result : Option Word)
    (done : Computed s result (run yes s)) :
    Computed s result (run ((yes ++ [.jump (span no)]) ++ no) s) := by
  cases result with
  | none =>
    simp [Computed] at done
    simp only [Computed, sequence, done]
  | some value =>
    obtain ⟨tmp, fl, h⟩ := done
    refine ⟨tmp, fl, ?_⟩
    simp only [sequence, h, run, step, if_true, perform]
    exact skipping no {s with rax := value, r11 := tmp, flags := fl}

-- `frame` counts the caller's words, including the return address.
structure Located (env : Bindings Word) (slots : Bindings Nat) (stack : List Word)
    (frame : Nat) : Prop where
  room : frame ≤ stack.length
  live : ∀ id, match slots id with
    | none => env id = none
    | some pos => pos + frame < stack.length ∧ ∃ v, env id = some v ∧ stack[pos]? = some v

theorem Located.push {env slots stack frame} (h : Located env slots stack frame) (x : Word) :
    Located env (raised slots) (x :: stack) frame := by
  refine ⟨Nat.le_succ_of_le h.room, ?_⟩
  intro id
  have loc := h.live id
  cases eq : slots id <;> simpa [raised, eq, Nat.succ_add] using loc

theorem Located.bind {env slots stack frame} (h : Located env slots stack frame)
    (id : Nat) (x : Word) :
    Located (update env id x) (update (raised slots) id 0) (x :: stack) frame := by
  refine ⟨(h.push x).room, ?_⟩
  intro k
  by_cases eq : k = id
  · simp [update, eq, Nat.lt_succ_of_le h.room]
  · simpa [update, eq] using (h.push x).live k

theorem expressionWith (body : Expr) (s : CPU) (ready : s.skip = 0)
    (env : Bindings Word) (slots : Bindings Nat) (frame : Nat)
    (layout : Located env slots s.stack frame) :
    Computed s (eval s.args s.r10 body env) (run (lower body slots) s) := by
  induction body generalizing s slots with
  | var id =>
    have loc := layout.live id
    rw [eval, lower]
    cases eq : slots id with
    | none =>
      simp [eq] at loc
      simp [loc, Computed, run, step, ready, perform]
    | some pos =>
      simp only [eq] at loc
      obtain ⟨_, v, e, address⟩ := loc
      rw [e]
      exact ⟨s.r11, s.flags, by simp [run, step, ready, perform, address]⟩
  | result =>
    exact ⟨s.r11, s.flags, by simp [lower, run, step, perform, ready]⟩
  | arg r =>
    exact ⟨s.r11, s.flags, by simp [lower, run, step, perform, ready]⟩
  | lit n =>
    exact ⟨s.r11, s.flags, by simp [lower, run, step, perform, ready]⟩
  | unary op arg ih =>
    have first := ih s ready slots layout
    rw [eval, lower, sequence]
    cases ev : eval s.args s.r10 arg env with
    | none =>
      simp [Computed, ev] at first
      simp [first, Computed]
    | some v =>
      simp only [Computed, ev] at first
      obtain ⟨tmp, fl, h⟩ := first
      rw [h]
      exact unaryCorrect op {s with rax := v, r11 := tmp, flags := fl, skip := 0} rfl
  | choose c yes no ihc ihy ihn =>
    have cond := ihc s ready slots layout
    rw [eval, lower, sequence]
    cases ev : eval s.args s.r10 c env with
    | none =>
      simp [Computed, ev] at cond
      simp [cond, Computed]
    | some v =>
      simp only [Computed, ev] at cond
      obtain ⟨tmp, fl, h⟩ := cond
      let next := {s with rax := v, r11 := tmp, flags := flagsAfter v v.toInt, skip := 0}
      have zero : (flagsAfter v v.toInt).zero = decide (v.toInt = 0) := rfl
      simp only [h, Option.bind_eq_bind, Option.bind, branch, run, step, if_true, perform, zero]
      by_cases hz : v.toInt = 0
      · simp only [if_pos hz, decide_eq_true hz, if_true]
        have skip := skipping (lower yes slots ++ [.jump (span (lower no slots))]) next
        simp only [next] at skip
        rw [sequence, skip]
        exact ihn next rfl slots layout
      · simp only [if_neg hz, decide_eq_false hz, Bool.false_eq_true, if_false]
        exact pastElse _ _ next _ (ihy next rfl slots layout)
  | bin op l r ihl ihr =>
    have left := ihl s ready slots layout
    rw [eval, lower]
    simp only [List.append_assoc, sequence]
    cases el : eval s.args s.r10 l env with
    | none =>
      simp [Computed, el] at left
      simp [left, Computed]
    | some x =>
      simp only [Computed, el] at left
      obtain ⟨tmp, fl, hLeft⟩ := left
      let pushed : CPU := {s with rax := x, r11 := tmp, flags := fl, skip := 0,
                                    stack := x :: s.stack}
      have right := ihr pushed rfl _ (layout.push x)
      change Computed pushed (eval s.args s.r10 r env) _ at right
      cases er : eval s.args s.r10 r env with
      | none =>
        simp [Computed, er] at right
        simp [hLeft, run, step, perform, Computed, pushed] at right ⊢
        rw [right]
      | some y =>
        simp only [Computed, er] at right
        obtain ⟨tmp', fl', hRight⟩ := right
        simp only [hLeft, run, step, if_true, perform, Option.bind_eq_bind,
          Option.bind_some, List.singleton_append, sequence]
        rw [hRight]
        exact operation op {s with rax := x, r11 := y, flags := fl', skip := 0} rfl


theorem expression (body : Expr) (s : CPU) (ready : s.skip = 0) :
    Computed s (eval s.args s.r10 body) (run (lower body) s) :=
  expressionWith body s ready _ _ s.stack.length ⟨Nat.le_refl _, fun _ => rfl⟩

-- Structured control keeps local word offsets distinct from the caller's stack.
def Distinct (slots : Bindings Nat) : Prop :=
  ∀ i j p, slots i = some p → slots j = some p → i = j

theorem Distinct.extend {slots} (unique : Distinct slots) (id : Nat) :
    Distinct (update (raised slots) id 0) := by
  intro i j pos hi hj
  by_cases a : i = id <;> by_cases b : j = id
  · exact a.trans b.symm
  · simp [update, raised, a, b] at hi hj
    obtain ⟨p, _, eq⟩ := hj
    omega
  · simp [update, raised, a, b] at hi hj
    obtain ⟨p, _, eq⟩ := hi
    omega
  · simp [update, raised, a, b] at hi hj
    obtain ⟨p, hp, ep⟩ := hi
    obtain ⟨q, hq, eq⟩ := hj
    have same : p = q := by omega
    subst q
    exact unique i j p hp hq

def removeLocal (env : Bindings Word) (id : Nat) : Bindings Word :=
  fun k => if k = id then none else env k

theorem Located.attach {env slots cells} (h : Located env slots cells 0) (tail : List Word) :
    Located env slots (cells ++ tail) tail.length := by
  refine ⟨by simp, ?_⟩
  intro id
  have loc := h.live id
  cases hi : slots id with
  | none => simpa [hi] using loc
  | some pos =>
    simp only [hi, Nat.add_zero] at loc
    simp only [List.length_append, Nat.add_lt_add_iff_right, List.getElem?_append_left loc.1]
    exact loc

theorem Located.release {env slots cells id x} (fresh : slots id = none)
    (h : Located env (update (raised slots) id 0) (x :: cells) 0) :
    Located (removeLocal env id) slots cells 0 := by
  refine ⟨Nat.zero_le _, ?_⟩
  intro k
  have loc := h.live k
  by_cases eq : k = id
  · simp [eq, fresh, removeLocal]
  · cases hk : slots k <;> simpa [removeLocal, update, raised, eq, hk] using loc

theorem Located.write {env slots cells id pos} (h : Located env slots cells 0)
    (unique : Distinct slots) (hit : slots id = some pos) (x : Word) :
    Located (update env id x) slots (cells.set pos x) 0 := by
  refine ⟨Nat.zero_le _, ?_⟩
  intro k
  have loc := h.live k
  by_cases same : k = id
  · subst k
    simp only [hit, Nat.add_zero] at loc
    simp [update, hit, loc.1, List.getElem?_set_self loc.1]
  · cases hk : slots k with
    | none => simpa [hk, same, update] using loc
    | some p =>
      have ne : pos ≠ p := by
        intro eq
        subst p
        exact same (unique k id pos hk hit)
      simpa [hk, same, update, List.getElem?_set_ne ne] using loc

inductive Block where
  | fallthrough
  | trap
  | ret (value : Expr)
  | bind (id : Nat) (value : Expr) (next : Block)
  | write (id : Nat) (value : Expr) (next : Block)
  | choose (cond : Expr) (yes no : Block)
  | seq (first next : Block)

inductive Exit where
  | stop (result : Option Word)
  | next (env : Bindings Word)

@[simp] def Exit.leave (id : Nat) : Exit → Exit
  | .stop v => .stop v
  | .next env => .next (removeLocal env id)

def Exit.value : Exit → Option Word
  | .stop v => v
  | .next _ => none

@[simp] theorem Exit.value_stop (v : Option Word) : (Exit.stop v).value = v := rfl

@[simp] theorem Exit.value_next (env : Bindings Word) : (Exit.next env).value = none := rfl

@[simp] theorem Exit.value_if (c : Prop) [Decidable c] (yes no : Exit) :
    (if c then yes else no).value = (if c then yes.value else no.value) := by
  split <;> rfl

@[simp] def executeBlock (a : Inputs) (old : Word) (b : Block) (env : Bindings Word) : Exit :=
  match b with
  | .fallthrough => .next env
  | .trap => .stop none
  | .ret e => .stop (eval a old e env)
  | .bind id e next =>
    match env id with
    | some _ => .stop none
    | none =>
      match eval a old e env with
      | none => .stop none
      | some v => (executeBlock a old next (update env id v)).leave id
  | .write id e next =>
    match env id with
    | none => .stop none
    | some _ =>
      match eval a old e env with
      | none => .stop none
      | some v => executeBlock a old next (update env id v)
  | .choose c yes no =>
    match eval a old c env with
    | none => .stop none
    | some v =>
      if v.toInt = 0 then executeBlock a old no env else executeBlock a old yes env
  | .seq first next =>
    match executeBlock a old first env with
    | .stop value => .stop value
    | .next env' => executeBlock a old next env'

@[simp] def resultOf (a : Inputs) (old : Word) (b : Block) : Option Word :=
  (executeBlock a old b (fun _ => none)).value

-- Only a block feeding a common continuation needs an exit tag in R11.
def lowerBlock (b : Block) (tag : Bool) (slots : Bindings Nat) : List Inst :=
  match b with
  | .fallthrough => if tag then [.zeroRight] else [.ud2]
  | .trap => [.ud2]
  | .ret v => lower v slots ++ (if tag then [.one] else [])
  | .bind id e next =>
    match slots id with
    | some _ => [.ud2]
    | none =>
      lower e slots ++ (.push :: (lowerBlock next tag (update (raised slots) id 0) ++
        [if tag then .dropStack else .popRight]))
  | .write id e next =>
    match slots id with
    | none => [.ud2]
    | some pos => lower e slots ++ (.writeStack (8 * pos) :: lowerBlock next tag slots)
  | .choose c yes no =>
    lower c slots ++ branch (lowerBlock yes tag slots) (lowerBlock no tag slots)
  | .seq first next =>
    let tail := lowerBlock next tag slots
    lowerBlock first true slots ++ (.testRight :: .jnzFar (span tail) :: tail)

def Completed (s : CPU) (tag : Bool) (slots : Bindings Nat) (n : Nat) (tail : List Word)
    (expected : Exit) (out : Except Stop CPU) : Prop :=
  match expected with
  | .stop none => out = .error .trap
  | .stop (some v) =>
    ∃ cells tmp flags, List.length cells = n ∧ out = .ok {s with
      stack := cells ++ tail, rax := v, r11 := if tag then 1 else tmp, flags := flags, skip := 0}
  | .next env =>
    if tag then
      ∃ cells v flags, List.length cells = n ∧ Located env slots cells 0 ∧ out = .ok {s with
        stack := cells ++ tail, rax := v, r11 := 0, flags := flags, skip := 0}
    else out = .error .trap

theorem Completed.ready {s tag slots n tail expected out} {t : CPU}
    (h : Completed s tag slots n tail expected out) (ok : out = .ok t) : t.skip = 0 := by
  rw [ok] at h
  cases expected with
  | stop result =>
    cases result with
    | none => simp [Completed] at h
    | some =>
      obtain ⟨_, _, _, _, e⟩ := h
      cases e
      rfl
  | next env =>
    cases tag with
    | false => simp [Completed] at h
    | true =>
      obtain ⟨_, _, _, _, _, e⟩ := h
      cases e
      rfl

theorem Completed.past {s tag slots n tail expected yes}
    (h : Completed s tag slots n tail expected (run yes s)) (no : List Inst) :
    Completed s tag slots n tail expected
      (run ((yes ++ [.jump (span no)]) ++ no) s) := by
  suffices same : run ((yes ++ [.jump (span no)]) ++ no) s = run yes s by
    rw [same]
    exact h
  rw [sequence, sequence]
  cases done : run yes s with
  | error => rfl
  | ok t =>
    have clear := h.ready done
    simp only [run, step, clear, if_true, perform]
    rw [skipping, ← clear]

theorem Completed.leave {s tag slots id n tail expected code} (fresh : slots id = none)
    (h : Completed s tag (update (raised slots) id 0) (n + 1) tail expected (run code s)) :
    Completed s tag slots n tail (expected.leave id)
      (run (code ++ [if tag then .dropStack else .popRight]) s) := by
  rw [sequence]
  cases expected with
  | stop result =>
    cases result with
    | none => simp only [Completed] at h; simp only [Completed, Exit.leave, h]
    | some v =>
      obtain ⟨cells, tmp, fl, len, done⟩ := h
      cases cells with
      | nil => simp at len
      | cons x cells =>
        simp only [List.length_cons, Nat.succ.injEq] at len
        refine ⟨cells, x, fl, len, ?_⟩
        cases tag <;> simp only [done, run, step, if_true, perform, List.cons_append,
          Bool.false_eq_true, if_false]
  | next env =>
    cases tag with
    | false =>
      simp only [Completed, Bool.false_eq_true, if_false] at h
      simp only [Exit.leave, Completed, Bool.false_eq_true, if_false, h]
    | true =>
      obtain ⟨cells, v, fl, len, located, done⟩ := h
      cases cells with
      | nil => simp at len
      | cons x cells =>
        simp only [List.length_cons, Nat.succ.injEq] at len
        refine ⟨cells, v, fl, len, located.release fresh, ?_⟩
        simp only [done, run, step, if_true, perform, List.cons_append]

theorem writeWithinLocals {s : CPU} {cells tail : List Word} {pos : Nat}
    (ready : s.skip = 0) (stack : s.stack = cells ++ tail) (ok : pos < cells.length) :
    step s (.writeStack (8 * pos)) = .ok {s with stack := cells.set pos s.rax ++ tail} := by
  have safe : pos < cells.length + tail.length := by omega
  simp [step, perform, ready, stack, safe, List.set_append_left pos s.rax ok]

theorem executeRhs {s : CPU} {env slots cells tail}
    (ready : s.skip = 0) (stack : s.stack = cells ++ tail)
    (layout : Located env slots cells 0) (e : Expr) :
    Computed s (eval s.args s.r10 e env) (run (lower e slots) s) := by
  apply expressionWith _ _ ready _ _ tail.length
  rw [stack]
  exact layout.attach tail

theorem blocks (b : Block) (s : CPU) (ready : s.skip = 0) (tag : Bool)
    (env : Bindings Word) (slots : Bindings Nat) (cells tail : List Word)
    (stack : s.stack = cells ++ tail) (layout : Located env slots cells 0)
    (unique : Distinct slots) :
    Completed s tag slots cells.length tail (executeBlock s.args s.r10 b env)
      (run (lowerBlock b tag slots) s) := by
  induction b generalizing s tag env slots cells with
  | fallthrough =>
    cases tag with
    | false => simp [Completed, lowerBlock, run, step, ready, perform]
    | true =>
      exact ⟨cells, s.rax, s.flags, rfl, layout,
        by simp [lowerBlock, run, step, perform, stack, ready]⟩
  | trap => simp [Completed, lowerBlock, run, step, ready, perform]
  | ret value =>
    have e := executeRhs ready stack layout value
    rw [lowerBlock, executeBlock, sequence]
    cases ev : eval s.args s.r10 value env with
    | none =>
      simp only [Computed, ev] at e
      simp only [Completed, e]
    | some v =>
      simp only [Computed, ev] at e
      obtain ⟨tmp, fl, done⟩ := e
      refine ⟨cells, tmp, fl, rfl, ?_⟩
      cases tag <;> simp [done, stack, run, step, perform]
  | bind id value next ih =>
    have loc := layout.live id
    rw [executeBlock, lowerBlock]
    cases atId : slots id with
    | some =>
      simp only [atId] at loc
      obtain ⟨_, _, bound, _⟩ := loc
      simp [bound, Completed, run, step, ready, perform]
    | none =>
      simp only [atId] at loc
      have e := executeRhs ready stack layout value
      simp only [loc, sequence]
      cases ev : eval s.args s.r10 value env with
      | none =>
        simp only [Computed, ev] at e
        simp only [Completed, e]
      | some v =>
        simp only [Computed, ev] at e
        obtain ⟨tmp, fl, done⟩ := e
        let pushed := {s with rax := v, r11 := tmp, flags := fl, skip := 0, stack := v :: s.stack}
        have nextOk := ih pushed rfl tag _ _ (v :: cells)
          (by simp [pushed, stack]) (layout.bind id v) (unique.extend id)
        simp only [done, run, step, if_true, perform]
        exact Completed.leave atId nextOk
  | write id value next ih =>
    have loc := layout.live id
    rw [executeBlock, lowerBlock]
    cases atId : slots id with
    | none =>
      simp only [atId] at loc
      simp [loc, Completed, run, step, ready, perform]
    | some pos =>
      simp only [atId, Nat.add_zero] at loc
      obtain ⟨inRange, _, bound, _⟩ := loc
      have e := executeRhs ready stack layout value
      simp only [bound, sequence]
      cases ev : eval s.args s.r10 value env with
      | none =>
        simp only [Computed, ev] at e
        simp only [Completed, e]
      | some v =>
        simp only [Computed, ev] at e
        obtain ⟨tmp, fl, done⟩ := e
        let stored := {s with rax := v, r11 := tmp, flags := fl, skip := 0, stack := cells.set pos v ++ tail}
        have nextOk := ih stored rfl tag _ _ (cells.set pos v) rfl
          (layout.write unique atId v) unique
        rw [List.length_set] at nextOk
        simp only [done, run]
        rw [writeWithinLocals (s := {s with rax := v, r11 := tmp, flags := fl, skip := 0}) rfl stack inRange]
        exact nextOk
  | choose cond yes no ihy ihn =>
    have e := executeRhs ready stack layout cond
    rw [executeBlock, lowerBlock, sequence]
    cases ev : eval s.args s.r10 cond env with
    | none =>
      simp only [Computed, ev] at e
      simp only [Completed, e]
    | some v =>
      simp only [Computed, ev] at e
      obtain ⟨tmp, fl, done⟩ := e
      let after := {s with rax := v, r11 := tmp, flags := flagsAfter v v.toInt, skip := 0}
      have zero : (flagsAfter v v.toInt).zero = decide (v.toInt = 0) := rfl
      simp only [done, branch, run, step, if_true, perform, zero]
      by_cases hz : v.toInt = 0
      · simp only [if_pos hz, decide_eq_true hz, if_true]
        have skip := skipping (lowerBlock yes tag slots ++
          [.jump (span (lowerBlock no tag slots))]) after
        simp only [after] at skip
        rw [sequence, skip]
        exact ihn after rfl tag env slots cells stack layout unique
      · simp only [if_neg hz, decide_eq_false hz, Bool.false_eq_true, if_false]
        exact (ihy after rfl tag env slots cells stack layout unique).past _
  | seq first next ihf ihn =>
    have before := ihf s ready true env slots cells stack layout unique
    rw [executeBlock, lowerBlock, sequence]
    cases flow : executeBlock s.args s.r10 first env with
    | stop result =>
      cases result with
      | none =>
        simp only [flow, Completed] at before
        simp only [Completed, before]
      | some v =>
        simp only [flow, Completed] at before
        obtain ⟨words, _, fl, len, done⟩ := before
        let flags := flagsAfter (1 : Word) (1 : Word).toInt
        refine ⟨words, 1, flags, len, ?_⟩
        simp only [done, run, step, if_true, perform, ite_self]
        have skip := skipping (lowerBlock next tag slots)
          {s with rax := v, r11 := 1, flags := flags, stack := words ++ tail}
        exact skip
    | next env' =>
      simp only [flow, Completed, if_true] at before
      obtain ⟨words, v, fl, len, newLayout, done⟩ := before
      let after := {s with rax := v, r11 := 0, flags := flagsAfter 0 0, stack := words ++ tail, skip := 0}
      have nextOk := ihn after rfl tag env' slots words rfl newLayout unique
      rw [len] at nextOk
      simp only [done, run, step, if_true, perform]
      exact nextOk

def bodyCode (b : Block) : List Inst := lowerBlock b false (fun _ => none)

theorem bodyCorrect (b : Block) (s : CPU) (ready : s.skip = 0) :
    Computed s (resultOf s.args s.r10 b) (run (bodyCode b) s) := by
  have h := blocks b s ready false (fun _ => none) (fun _ => none) [] s.stack
    rfl ⟨by simp, fun _ => rfl⟩ (by simp [Distinct])
  unfold resultOf
  cases flow : executeBlock s.args s.r10 b (fun _ => none) with
  | next env =>
    simp only [flow, Completed, Bool.false_eq_true, if_false] at h
    exact h
  | stop result =>
    cases result with
    | none =>
      simp only [flow, Completed] at h
      exact h
    | some v =>
      simp only [flow, Completed] at h
      obtain ⟨cells, tmp, fl, len, done⟩ := h
      have empty : cells = [] := List.length_eq_zero_iff.mp len
      subst cells
      exact ⟨tmp, fl, done⟩

namespace Stack

def release (n : Nat) : List Inst := List.replicate n .popRight

theorem releaseCorrect (s : CPU) (cells tail : List Word)
    (ready : s.skip = 0) (stack : s.stack = cells ++ tail) :
    ∃ tmp, run (release cells.length) s = .ok {s with r11 := tmp, stack := tail} := by
  induction cells generalizing s with
  | nil =>
    simp only [List.nil_append] at stack
    exact ⟨s.r11, by rw [← stack]; rfl⟩
  | cons v rest ih =>
    let t := {s with r11 := v, stack := rest ++ tail}
    obtain ⟨tmp, done⟩ := ih t ready rfl
    refine ⟨tmp, ?_⟩
    simp only [release, List.length_cons, List.replicate_succ, run, step, ready,
      if_true, perform, stack, List.cons_append]
    simpa only [t, ready, release] using done

theorem releaseBytes (n : Nat) : span (release n) = 2 * n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [release, List.replicate_succ, span, Inst.width] at ih ⊢
    omega

end Stack

structure Function where
  pre : List Expr
  body : Block
  post : List Expr

def conditions (a : Inputs) (result : Word) (clauses : List Expr)
    (env : Bindings Word := fun _ => none) : Option Bool :=
  match clauses with
  | [] => some true
  | c :: rest =>
    match eval a result c env with
    | none => none
    | some v => if v.toInt = 0 then some false else conditions a result rest env

def meaning (f : Function) (a : Inputs) (old : Word) : Option Word :=
  if conditions a old f.pre = some true then
    match resultOf a old f.body with
    | none => none
    | some v => if conditions a v f.post = some true then some v else none
  else none

def tests (clauses : List Expr) (slots : Bindings Nat := fun _ => none) : List Inst :=
  match clauses with
  | [] => []
  | c :: rest => lower c slots ++ [.test, .jnz, .ud2] ++ tests rest slots

def finish : List Expr → List Inst
  | [] => [.ret]
  | c :: cs => .saveResult :: (tests (c :: cs) ++ [.readResult, .ret])

def compile (f : Function) : List Inst :=
  tests f.pre ++ bodyCode f.body ++ finish f.post

def Tested (s : CPU) (v : Option Bool) (out : Except Stop CPU) : Prop :=
  if v = some true then
    ∃ x tmp flags, out = .ok {s with rax := x, r11 := tmp, flags := flags, skip := 0}
  else out = .error .trap

theorem predicatesWith (cs : List Expr) (s : CPU) (ready : s.skip = 0)
    (env : Bindings Word) (slots : Bindings Nat) (frame : Nat)
    (layout : Located env slots s.stack frame) :
    Tested s (conditions s.args s.r10 cs env) (run (tests cs slots) s) := by
  induction cs generalizing s with
  | nil =>
    simp only [Tested, conditions, if_true]
    exact ⟨s.rax, s.r11, s.flags, by rw [← ready]; rfl⟩
  | cons c cs ih =>
    have correct := expressionWith c s ready env slots frame layout
    rw [tests, conditions, sequence, sequence]
    cases ev : eval s.args s.r10 c env with
    | none =>
      simp [Computed, ev] at correct
      simp [correct, Tested]
    | some v =>
      simp only [Computed, ev] at correct
      obtain ⟨tmp, fl, done⟩ := correct
      by_cases hz : v.toInt = 0
      · simp [done, run, step, perform, Inst.width, flagsAfter, hz, Tested]
      · let next := {s with rax := v, r11 := tmp, flags := flagsAfter v v.toInt, skip := 0}
        have h := ih next rfl layout
        simpa [done, run, step, perform, Inst.width, flagsAfter, hz, Tested, next] using h

theorem predicates (cs : List Expr) (s : CPU) (ready : s.skip = 0) :
    Tested s (conditions s.args s.r10 cs) (run (tests cs) s) :=
  predicatesWith cs s ready _ _ s.stack.length ⟨Nat.le_refl _, fun _ => rfl⟩

theorem finish_correct (post : List Expr) (s : CPU) (ra : Word)
    (stack : List Word) (ready : s.skip = 0) (frame : s.stack = ra :: stack) :
    run (finish post) s =
      .error (if conditions s.args s.rax post = some true
              then .returned s.rax ra stack else .trap) := by
  cases post with
  | nil => simp [finish, run, step, perform, ready, frame, conditions]
  | cons c cs =>
    let saved := {s with r10 := s.rax}
    have checks := predicates (c :: cs) saved ready
    simp only [Tested] at checks
    simp only [finish, run, step, ready, if_true, perform, sequence]
    split at checks
    · rename_i passed
      obtain ⟨x, tmp, fl, success⟩ := checks
      simp [saved, ready, frame] at success passed
      simp [run, step, perform, frame, ready, passed, success]
    · rename_i failed
      simp [saved, ready] at checks failed
      simp [ready, failed, checks]

-- Count syntax nodes once, including a shared suffix exactly once at each sequence.
def Expr.nodes : Expr → Nat
  | .unary _ v => 1 + v.nodes
  | .bin _ v next => 1 + v.nodes + next.nodes
  | .choose c yes no => 1 + c.nodes + yes.nodes + no.nodes
  | _ => 1

def Block.nodes : Block → Nat
  | .ret e => 1 + e.nodes
  | .bind _ e next | .write _ e next => 1 + e.nodes + next.nodes
  | .choose c yes no => 1 + c.nodes + yes.nodes + no.nodes
  | .seq first next => 1 + first.nodes + next.nodes
  | .trap | .fallthrough => 1

def conditionNodes : List Expr → Nat
  | [] => 0
  | c :: rest => 1 + c.nodes + conditionNodes rest

def Function.codeBound (f : Function) : Nat :=
  7 + 28 * (conditionNodes f.pre + f.body.nodes + conditionNodes f.post)

theorem spanAppend (a b : List Inst) : span (a ++ b) = span a + span b := by
  induction a with
  | nil => simp [span]
  | cons _ _ ih => simp only [List.cons_append, span, ih, Nat.add_assoc]

theorem spanBranch (yes no : List Inst) :
    span (branch yes no) = 14 + span yes + span no := by
  simp only [branch, span, spanAppend, Inst.width]
  omega

theorem spanUnary (op : Unary) : span op.code ≤ 28 := by
  cases op with
  | low k => cases k <;> decide
  | cast src dst =>
    have bound : span dst.checkCode ≤ 21 := by
      cases dst
      all_goals try rename_i k; cases k
      all_goals decide
    rw [Unary.code]
    split
    · simp only [span, Inst.width]
      omega
    · omega

theorem spanOperation (op : Op) : span op.code ≤ 23 := by
  cases op with
  | shift op k => simp [Op.code, span, Inst.width]
  | _ => rename_i kind; cases kind <;> decide

theorem spanExpression (e : Expr) (slots : Bindings Nat) :
    span (lower e slots) ≤ 28 * e.nodes := by
  induction e generalizing slots with
  | var id =>
    cases loc : slots id <;> simp [lower, loc, span, Inst.width, Expr.nodes]
  | arg | result | lit => simp [lower, span, Inst.width, Expr.nodes]
  | unary op arg ih =>
    specialize ih slots
    have limit := spanUnary op
    simp only [lower, spanAppend, Expr.nodes]
    omega
  | bin op l r ihl ihr =>
    specialize ihl slots
    specialize ihr (raised slots)
    have limit := spanOperation op
    simp only [lower, spanAppend, span, Inst.width, Expr.nodes]
    omega
  | choose c yes no ihc ihy ihn =>
    specialize ihc slots
    specialize ihy slots
    specialize ihn slots
    simp only [lower, spanAppend, spanBranch, Expr.nodes]
    omega

theorem spanBlock (b : Block) (tag : Bool) (slots : Bindings Nat) :
    span (lowerBlock b tag slots) ≤ 28 * b.nodes := by
  induction b generalizing tag slots with
  | trap | fallthrough =>
    cases tag <;> simp [lowerBlock, span, Inst.width, Block.nodes]
  | ret e =>
    have h := spanExpression e slots
    cases tag <;> simp [lowerBlock, spanAppend, span, Inst.width, Block.nodes] <;> omega
  | bind id e next ih =>
    have h := spanExpression e slots
    specialize ih tag (update (raised slots) id 0)
    cases loc : slots id <;> cases tag <;>
      simp [lowerBlock, loc, spanAppend, span, Inst.width, Block.nodes] at ih ⊢ <;> omega
  | write id e next ih =>
    have h := spanExpression e slots
    specialize ih tag slots
    cases loc : slots id <;>
      simp [lowerBlock, loc, spanAppend, span, Inst.width, Block.nodes] <;> omega
  | choose cond yes no ihy ihn =>
    have h := spanExpression cond slots
    specialize ihy tag slots
    specialize ihn tag slots
    simp only [lowerBlock, spanAppend, spanBranch, Block.nodes]
    omega
  | seq first next ihf ihn =>
    specialize ihf true slots
    specialize ihn tag slots
    simp only [lowerBlock, spanAppend, span, Inst.width, Block.nodes]
    omega

theorem spanTests (cs : List Expr) (slots : Bindings Nat := fun _ => none) :
    span (tests cs slots) ≤ 28 * conditionNodes cs := by
  induction cs with
  | nil => simp [tests, span, conditionNodes]
  | cons c rest ih =>
    have h := spanExpression c slots
    simp only [tests, spanAppend, span, Inst.width, conditionNodes]
    omega

theorem spanFinish (post : List Expr) : span (finish post) ≤ 7 + 28 * conditionNodes post := by
  have h := spanTests post
  cases post with
  | nil => simp [finish, span, Inst.width, conditionNodes]
  | cons c rest =>
    simp only [finish, span, spanAppend, Inst.width]
    omega

theorem decodedWidth {code : List Inst} {text : List Nat} (decoding : decode text = some code) :
    span code = text.length := by
  unfold decode at decoding
  split at decoding
  · cases eq : decodeSized text with
    | none => simp [eq] at decoding
    | some code =>
      simp [eq] at decoding
      rw [← decoding]
      exact code.property
  · contradiction

theorem byteBound (f : Function) (text : List Nat) (decoding : decode text = some (compile f)) :
    text.length ≤ f.codeBound := by
  have bytes := decodedWidth decoding
  have pre := spanTests f.pre
  have main := spanBlock f.body false (fun _ => none)
  have post := spanFinish f.post
  rw [← bytes]
  simp only [compile, spanAppend, bodyCode, Function.codeBound]
  omega

-- Execution only jumps forward. Every decoded PUSH can add at most one
-- word, counted even when a branch skips it or a later POP releases it.
def Inst.pushed : Inst → Nat
  | .push | .pushCX | .pushDX => 1
  | _ => 0

def pushes : List Inst → Nat
  | [] => 0
  | i :: rest => i.pushed + pushes rest

def Function.stackWords (f : Function) : Nat := pushes (compile f)

theorem pushesAppend (a b : List Inst) : pushes (a ++ b) = pushes a + pushes b := by
  induction a with
  | nil => simp [pushes]
  | cons _ _ ih => simp only [List.cons_append, pushes, ih, Nat.add_assoc]

theorem pushesSpan (code : List Inst) : pushes code ≤ span code := by
  induction code with
  | nil => exact Nat.le_refl 0
  | cons i rest ih =>
    apply Nat.add_le_add _ ih
    have atMostOne : i.pushed ≤ 1 := by
      cases i <;> first | exact Nat.zero_le _ | exact Nat.le_refl _
    exact Nat.le_trans atMostOne i.widthPositive

theorem performPushes (s t : CPU) (i : Inst) (ok : perform s i = .ok t) :
    t.stack.length ≤ s.stack.length + i.pushed := by
  cases i <;> simp only [perform, divide, unsignedDivide, Inst.pushed] at ok ⊢
  all_goals repeat' split at ok
  all_goals cases ok <;> simp_all

theorem stepPushes (s t : CPU) (i : Inst) (ok : step s i = .ok t) :
    t.stack.length ≤ s.stack.length + i.pushed := by
  unfold step at ok
  split at ok
  · exact performPushes s t i ok
  · split at ok <;> cases ok <;> simp

theorem runPushes (code : List Inst) (s t : CPU) (ok : run code s = .ok t) :
    t.stack.length ≤ s.stack.length + pushes code := by
  induction code generalizing s with
  | nil =>
    simp only [run, Except.ok.injEq] at ok
    simp [pushes, ok]
  | cons i rest ih =>
    rw [run] at ok
    cases h : step s i with
    | error reason => simp [h] at ok
    | ok next =>
      simp only [h] at ok
      have first := stepPushes s next i h
      specialize ih next ok
      rw [pushes]
      omega

def StackBound (f : Function) (text : List Nat) : Prop :=
  f.stackWords ≤ text.length ∧
  ∀ (front back : List Inst) (s t : CPU), decode text = some (front ++ back) →
    run front s = .ok t → t.stack.length ≤ s.stack.length + f.stackWords

theorem stackBound (f : Function) (text : List Nat) (decoding : decode text = some (compile f)) :
    StackBound f text := by
  constructor
  · rw [← decodedWidth decoding]
    exact pushesSpan (compile f)
  · intro front back s t bytes ok
    have eq : compile f = front ++ back := Option.some.inj (decoding.symm.trans bytes)
    unfold Function.stackWords
    rw [eq, pushesAppend]
    have := runPushes front s t ok
    omega

def Preserves (f : Function) (text : List Nat) : Prop :=
  text.length ≤ f.codeBound ∧ StackBound f text ∧
  ∀ (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word),
    execute text {initial with args := a, stack := ra :: stack, skip := 0} =
      observation (meaning f a initial.r10) ra stack

theorem translation (f : Function) (text : List Nat)
    (decoding : decode text = some (compile f)) : Preserves f text := by
  refine ⟨byteBound f text decoding, stackBound f text decoding, ?_⟩
  intro a initial ra stack
  let s := {initial with args := a, stack := ra :: stack, skip := 0}
  have checks := predicates f.pre s rfl
  simp only [Tested] at checks
  simp only [execute, decoding, compile, sequence, meaning]
  split at checks
  · rename_i passed
    obtain ⟨x, tmp, fl, start⟩ := checks
    let next := {s with rax := x, r11 := tmp, flags := fl, skip := 0}
    have e := bodyCorrect f.body next rfl
    simp only [s] at passed start
    simp only [start, passed, if_true]
    cases ev : resultOf a initial.r10 f.body with
    | none =>
      simp only [Computed, next, s, ev] at e
      rw [e]
      rfl
    | some y =>
      simp only [Computed, next, s, ev] at e
      obtain ⟨tmp', fl', done⟩ := e
      let last := {s with rax := y, r11 := tmp', flags := fl'}
      have exits := finish_correct f.post last ra stack rfl rfl
      simp only [last, s] at exits
      simp only [done, exits]
      split <;> rfl
  · rename_i failed
    simp [s] at failed checks
    simp [checks, failed, observation]


def Meets (f : Function) : Prop :=
  (∃ a, conditions a 0 f.pre = some true) ∧
  ∀ a old,
    conditions a old f.pre ≠ none ∧
    (conditions a old f.pre = some true →
      (∀ v, conditions a v f.post ≠ none) ∧
      ∃ value, resultOf a old f.body = some value ∧ conditions a value f.post = some true)

def Certified (f : Function) (text : List Nat) : Prop :=
  Preserves f text ∧ Meets f ∧
  ∀ (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word),
    conditions a initial.r10 f.pre = some true →
    ∃ v, execute text {initial with args := a, stack := ra :: stack, skip := 0} =
           .returned v ra stack ∧ conditions a v f.post = some true

theorem link {f : Function} {text : List Nat} (code : Preserves f text)
    (proof : Meets f) : Certified f text := by
  refine ⟨code, proof, ?_⟩
  intro a initial ra stack entry
  obtain ⟨v, body, post⟩ := ((proof.2 a initial.r10).2 entry).2
  refine ⟨v, ?_, post⟩
  rw [code.2.2]
  simp only [meaning, entry, body, post, if_true, observation]

-- These decimal numerals are bytes extracted from the object. Construct
-- the same List Nat without resolving OfNat at every instruction byte.
open Lean Elab Term in
elab "instructionBytes[" bytes:num,* "]" : term => do
  let nat := Lean.mkConst `Nat
  let cons := mkApp (Lean.mkConst `List.cons [.zero]) nat
  let mut result := mkApp (Lean.mkConst `List.nil [.zero]) nat
  for b in bytes.getElems.reverse do
    if b.getNat > 255 then throwError "invalid instruction byte"
    result := mkApp2 cons (mkRawNatLit b.getNat) result
  return result

-- Keep proof input in a single term. Command syntax and arbitrary tactic code
-- must not be able to replace the generated subject, target or theorem.
private def proofSyntax (node : Lean.Syntax) : Bool :=
  let kind := node.getKind
  if Lean.Name.isPrefixOf `Lean.Parser.Tactic kind then
    [`tacticSeq, `tacticSeq1Indented, `tacticSeqBracketed, `constructor, `exact, `intro,
     `intros, `obtain, `rcases, `rcasesPatMed, `rcasesPat.tuple, `rcasesPatLo,
     `rcasesPat.one, `tacticHave_, `omega, `optConfig, `location, `locationHyp,
     `locationType, `elimTarget, `rwSeq, `rwRuleSeq, `rwRule, `cases, `apply,
     `renameI, `refine, `decide, `contradiction, `tacticRfl, `simp, `simpAll,
     `simpLemma, `simpa, `split, `«tactic_<;>_», `unfold, `change,
     `specialize, `assumption, `left, `right].any fun n =>
       kind == Lean.Name.append `Lean.Parser.Tactic n
  else
    ![`str, `Lean.Parser.Term.runElab, `Lean.Parser.Term.sorry, `Lean.Parser.Term.do].contains kind

open Lean Elab Term in
elab "inputProof " proof:str : term <= expected => do
  let syn ← ofExcept <| Parser.runParserCategory (← getEnv) `term proof.getString
  if let some bad := syn.find? (fun node => !proofSyntax node) then
    throwError "unsupported proof syntax {bad.getKind}"
  elabTermEnsuringType syn expected
