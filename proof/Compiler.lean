import Std

namespace Vela

abbrev Word := BitVec 64

inductive Arg where
  | rdi | rsi | rdx | rcx | r8 | r9

abbrev Inputs := Arg → Word

inductive Expr where
  | arg (reg : Arg)

def eval (a : Inputs) : Expr → Option Word
  | .arg r => some (a r)

inductive Inst where
  | loadArg (reg : Arg)
  | ret

def lower : Expr → List Inst
  | .arg r => [.loadArg r]

def decode : List Nat → Option (List Inst)
  | [] => some []
  | 72 :: 137 :: 248 :: t => (.loadArg .rdi :: ·) <$> decode t
  | 72 :: 137 :: 240 :: t => (.loadArg .rsi :: ·) <$> decode t
  | 72 :: 137 :: 208 :: t => (.loadArg .rdx :: ·) <$> decode t
  | 72 :: 137 :: 200 :: t => (.loadArg .rcx :: ·) <$> decode t
  | 76 :: 137 :: 192 :: t => (.loadArg .r8 :: ·) <$> decode t
  | 76 :: 137 :: 200 :: t => (.loadArg .r9 :: ·) <$> decode t
  | 195 :: t => (.ret :: ·) <$> decode t
  | _ => none

structure CPU where
  rax : Word
  stack : List Word

inductive Stop where
  | invalid
  | trap
  | returned (value returnAddress : Word) (stack : List Word)

def step (a : Inputs) (s : CPU) : Inst → Except Stop CPU
  | .loadArg r => .ok {s with rax := a r}
  | .ret =>
    match s.stack with
    | [] => .error .invalid
    | ra :: rest => .error (.returned s.rax ra rest)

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
    execute text a {initial with stack := ra :: stack} =
      observation (eval a body) ra stack

theorem translation (body : Expr) (text : List Nat)
    (decoding : decode text = some (lower body ++ [.ret])) : Preserves body text := by
  intro a initial ra stack
  unfold execute
  rw [decoding]
  cases body <;> rfl
