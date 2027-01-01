import Std

namespace Vela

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

inductive Expr where
  | arg (reg : Arg)
  | lit (value : Word)
  | bin (op : Bin) (left right : Expr)

def eval (a : Inputs) : Expr → Option Word
  | .arg r => some (a r)
  | .lit n => some n
  | .bin op l r => do
    let x ← eval a l
    let y ← eval a r
    checked (op.math x.toInt y.toInt)

inductive Inst where
  | loadArg (reg : Arg)
  | movabs (value : Word)
  | push | pop | saveRight
  | alu (op : Bin)
  | jno | ud2
  | ret

def lower : Expr → List Inst
  | .arg r => [.loadArg r]
  | .lit n => [.movabs n]
  | .bin op l r =>
    lower l ++ [.push] ++ lower r ++ [.saveRight, .pop, .alu op, .jno, .ud2]

def littleEndian (bytes : List Nat) : Word :=
  BitVec.ofNat 64 (bytes.foldr (fun b n => b + 256 * n) 0)

def decode : List Nat → Option (List Inst)
  | [] => some []
  | 72 :: 184 :: a :: b :: c :: d :: e :: f :: g :: h :: t =>
    (.movabs (littleEndian [a,b,c,d,e,f,g,h]) :: ·) <$> decode t
  | 72 :: 137 :: 248 :: t => (.loadArg .rdi :: ·) <$> decode t
  | 72 :: 137 :: 240 :: t => (.loadArg .rsi :: ·) <$> decode t
  | 72 :: 137 :: 208 :: t => (.loadArg .rdx :: ·) <$> decode t
  | 72 :: 137 :: 200 :: t => (.loadArg .rcx :: ·) <$> decode t
  | 76 :: 137 :: 192 :: t => (.loadArg .r8 :: ·) <$> decode t
  | 76 :: 137 :: 200 :: t => (.loadArg .r9 :: ·) <$> decode t
  | 80 :: t => (.push :: ·) <$> decode t
  | 88 :: t => (.pop :: ·) <$> decode t
  | 73 :: 137 :: 195 :: t => (.saveRight :: ·) <$> decode t
  | 76 :: 1 :: 216 :: t => (.alu .add :: ·) <$> decode t
  | 76 :: 41 :: 216 :: t => (.alu .sub :: ·) <$> decode t
  | 73 :: 15 :: 175 :: 195 :: t => (.alu .mul :: ·) <$> decode t
  | 113 :: 2 :: t => (.jno :: ·) <$> decode t
  | 15 :: 11 :: t => (.ud2 :: ·) <$> decode t
  | 195 :: t => (.ret :: ·) <$> decode t
  | _ => none

structure CPU where
  rax : Word
  r11 : Word
  overflow : Bool
  stack : List Word
  skip : Bool

inductive Stop where
  | invalid
  | trap
  | returned (value returnAddress : Word) (stack : List Word)

def Bin.machine (x y : Word) : Bin → Word
  | .add => x + y
  | .sub => x - y
  | .mul => x * y

def perform (a : Inputs) (s : CPU) : Inst → Except Stop CPU
    | .loadArg r => .ok {s with rax := a r}
    | .movabs n => .ok {s with rax := n}
    | .push => .ok {s with stack := s.rax :: s.stack}
    | .pop =>
      match s.stack with
      | [] => .error .invalid
      | v :: rest => .ok {s with rax := v, stack := rest}
    | .saveRight => .ok {s with r11 := s.rax}
    | .alu op =>
      let result := op.machine s.rax s.r11
      let full := op.math s.rax.toInt s.r11.toInt
      .ok {s with rax := result, overflow := decide (result.toInt ≠ full)}
    | .jno => .ok {s with skip := !s.overflow}
    | .ud2 => .error .trap
    | .ret =>
      match s.stack with
      | [] => .error .invalid
      | ra :: rest => .error (.returned s.rax ra rest)

def step (a : Inputs) (s : CPU) (i : Inst) : Except Stop CPU :=
  if s.skip then
    -- The only supported jump skips the two bytes of the immediately following UD2.
    match i with
    | .ud2 => .ok {s with skip := false}
    | _ => .error .invalid
  else perform a s i

def run (a : Inputs) : List Inst → CPU → Except Stop CPU
  | [], s => .ok s
  | i :: is, s =>
    match step a s i with
    | .ok next => run a is next
    | .error stop => .error stop

def execute (text : List Nat) (a : Inputs) (s : CPU) : Stop :=
  match decode text with
  | none => .invalid
  | some code =>
    match run a code s with
    | .ok _ => .invalid
    | .error reason => reason

def observation (value : Option Word) (ra : Word) (stack : List Word) : Stop :=
  match value with
  | none => .trap
  | some v => .returned v ra stack

def Preserves (body : Expr) (text : List Nat) : Prop :=
  ∀ (a : Inputs) (initial : CPU) (ra : Word) (stack : List Word),
    execute text a {initial with stack := ra :: stack, skip := false} =
      observation (eval a body) ra stack

theorem sequence (a : Inputs) (i j : List Inst) (s : CPU) :
    run a (i ++ j) s = match run a i s with
      | .ok t => run a j t
      | .error e => .error e := by
  induction i generalizing s with
  | nil => rfl
  | cons m ms ih =>
    simp only [List.cons_append, run]
    cases step a s m with
    | ok t => exact ih t
    | error => rfl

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
  | some v => ∃ scratch flags, out = .ok {s with rax := v, r11 := scratch, overflow := flags, skip := false}

theorem arithmetic (a : Inputs) (op : Bin) (s : CPU) (ready : s.skip = false) :
    Computed s (checked (op.math s.rax.toInt s.r11.toInt)) (run a [.alu op, .jno, .ud2] s) := by
  have same := signFits (op.math s.rax.toInt s.r11.toInt)
  rw [wrapped] at same
  unfold checked
  split
  · rename_i h
    have fits := same.mpr h
    rw [wrapped]
    exact ⟨s.r11, false, by simp [run, step, perform, ready, fits]⟩
  · rename_i h
    have over := mt same.mp h
    simp [Computed, run, step, perform, ready, over]

theorem expression (a : Inputs) (body : Expr) (s : CPU) (ready : s.skip = false) :
    Computed s (eval a body) (run a (lower body) s) := by
  induction body generalizing s with
  | arg r =>
    exact ⟨s.r11, s.overflow, by simp [lower, run, step, perform, ready]⟩
  | lit n =>
    exact ⟨s.r11, s.overflow, by simp [lower, run, step, perform, ready]⟩
  | bin op l r ihl ihr =>
    have left := ihl s ready
    rw [eval, lower]
    simp only [List.append_assoc, sequence]
    cases el : eval a l with
    | none =>
      simp [Computed, el] at left
      simp [left, Computed]
    | some x =>
      simp only [Computed, el] at left
      obtain ⟨tmp, fl, hLeft⟩ := left
      let pushed : CPU := {s with rax := x, r11 := tmp, overflow := fl, skip := false,
                                    stack := x :: s.stack}
      have right := ihr pushed rfl
      cases er : eval a r with
      | none =>
        simp [Computed, er] at right
        simp [hLeft, run, step, perform, Computed, pushed] at right ⊢
        rw [right]
      | some y =>
        simp only [Computed, er] at right
        obtain ⟨tmp', fl', hRight⟩ := right
        simp only [hLeft, run, step, Bool.false_eq_true, if_false, perform, Option.bind_eq_bind,
          Option.bind_some, List.singleton_append, sequence]
        rw [hRight]
        exact arithmetic a op {s with rax := x, r11 := y, overflow := fl', skip := false} rfl

theorem translation (body : Expr) (text : List Nat)
    (decoding : decode text = some (lower body ++ [.ret])) : Preserves body text := by
  intro a initial ra stack
  let s := {initial with stack := ra :: stack, skip := false}
  have correct := expression a body s rfl
  unfold execute
  simp only [decoding, sequence]
  cases ev : eval a body with
  | none =>
    simp [Computed, ev] at correct
    rw [correct]
    rfl
  | some value =>
    simp only [Computed, ev] at correct
    obtain ⟨tmp, fl, done⟩ := correct
    rw [done]
    rfl
