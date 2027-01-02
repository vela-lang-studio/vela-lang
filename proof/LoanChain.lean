
namespace Borrow.Chain

-- A finite prefix of a flat array of i64 cells. Stores outside the prefix
-- are immaterial. The front end keeps the local count fixed during a call.
structure Layout where
  base : Nat
  count : Nat
  header : 12 ≤ base
  fits : base + 11 * count < 2^63

def Layout.local (l : Layout) (root : Nat) : Nat := l.base + 11 * root

abbrev Memory := Nat → Int

def write (m : Memory) (i : Nat) (value : Int) : Memory :=
  fun j => if j = i then value else m j

def top (l : Layout) : List Loan → Int
  | [] => -1
  | a :: _ => l.local a.root

-- Inactive previous pointers may be stale. A live slot occurs exactly
-- once along the chain, with a representable nonzero signed temporary.
def Links (l : Layout) (m : Memory) : List Loan → Prop
  | [] => True
  | a :: rest =>
    a.root < l.count ∧ a.stamp + 1 < 2^63 ∧ slot a.root rest = 0 ∧
    m (l.local a.root + 6) = top l rest ∧ Links l m rest

structure Stores (l : Layout) (m : Memory) (chain : List Loan) : Prop where
  head : m 6 = top l chain
  slots : ∀ r, r < l.count → m (l.local r + 4) = slot r chain
  links : Links l m chain

def Represents (l : Layout) (m : Memory) (loans : List Loan) : Prop :=
  Compatible loans ∧ Stores l m (compact loans)

variable {l : Layout} {m : Memory} {chain loans : List Loan}

theorem initial (head : m 6 = -1)
    (empty : ∀ r, r < l.count → m (l.local r + 4) = 0) :
    Represents l m [] := ⟨trivial, head, empty, trivial⟩

theorem localBounds (r : Nat) (valid : r < l.count) :
    12 ≤ l.local r ∧ l.local r + 6 < l.base + 11 * l.count ∧ l.local r + 6 < 2^63 := by
  have := l.header
  have := l.fits
  unfold Layout.local
  omega

private theorem freeSlot (r : Nat) (xs : List Loan) :
    slot r xs = 0 ↔ ∀ a ∈ xs, a.root ≠ r := by
  induction xs with
  | nil => simp [slot]
  | cons a xs ih =>
    have nonzero : code a ≠ 0 := by
      simp only [code]
      split <;> omega
    by_cases same : a.root = r <;> simp [slot, same, nonzero, ih]

private theorem signedSlot (r : Nat) (links : Links l m chain) :
    -(2^63) < slot r chain ∧ slot r chain < 2^63 := by
  induction chain with
  | nil => simp [slot]
  | cons a rest ih =>
    obtain ⟨_, limit, _, _, tail⟩ := links
    rw [slot]
    split
    · simp only [code]
      split <;> omega
    · exact ih tail

private theorem keepLinks {m' : Memory} (links : Links l m chain)
    (unchanged : ∀ a ∈ chain, m' (l.local a.root + 6) = m (l.local a.root + 6)) :
    Links l m' chain := by
  induction chain with
  | nil => trivial
  | cons a rest ih =>
    obtain ⟨ok, limit, free, prior, tail⟩ := links
    exact ⟨ok, limit, free, (unchanged a (by simp)).trans prior,
      ih tail (fun b hb => unchanged b (by simp [hb]))⟩

-- Preserve the former head in this local before replacing it.
def install (m : Memory) (i : Nat) (mark : Int) : Memory :=
  write (write (write m (i + 6) (m 6)) 6 i) (i + 4) mark

private theorem installStores (h : Stores l m chain) (a : Loan) (valid : a.root < l.count)
    (fits : a.stamp + 1 < 2^63) (free : slot a.root chain = 0) :
    Stores l (install m (l.local a.root) (code a)) (a :: chain) := by
  have := l.header
  constructor
  · simp only [install, write, top, Layout.local]
    split <;> first | rfl | omega
  · intro r ok
    rw [slot, ← h.slots r ok]
    simp only [install, write, Layout.local]
    repeat' split
    all_goals first | rfl | omega
  · refine ⟨valid, fits, free, ?_, keepLinks h.links ?_⟩
    · rw [← h.head]
      simp only [install, write, Layout.local]
      repeat' split
      all_goals first | rfl | contradiction | omega
    · intro b mem
      have := (freeSlot a.root chain).mp free b mem
      simp only [install, write, Layout.local]
      repeat' split
      all_goals first | rfl | contradiction | omega

-- A zero hold checks the access without installing a loan.
structure Request where
  root : Nat
  exclusive : Bool
  hold : Nat
  pos : Nat

def Request.valid (q : Request) (l : Layout) : Prop :=
  q.root < l.count ∧ q.hold < 2^63

def Request.loan (q : Request) : Loan :=
  ⟨q.root, q.exclusive, q.hold - 1⟩

def word (value : Int) : Int := (BitVec.ofInt 64 value).toInt

theorem noWrap (n : Nat) (fits : n < 2^63) :
    word n = n ∧ word (-(n : Int)) = -(n : Int) := by
  constructor <;> exact BitVec.toInt_ofInt_eq_self (by decide) (by omega) (by omega)

def Request.signed (q : Request) : Int :=
  if q.exclusive then word (-(q.hold : Int)) else word q.hold

private theorem signedCode (q : Request) (fits : q.hold < 2^63) (nz : q.hold ≠ 0) :
    q.signed = code q.loan := by
  simp only [Request.signed, (noWrap _ fits).1, (noWrap _ fits).2, code, Request.loan]
  split <;> omega

-- Each invocation may have its own unrelated registers and return stack.
structure Frame where
  cpu : Xeno.CPU
  ra : Xeno.Word
  stack : List Xeno.Word

def arguments (f : Frame) (v : Int) (q : Request) : Xeno.Inputs
  | .rdi => BitVec.ofInt 64 v
  | .rsi => if q.exclusive then 1#64 else 0#64
  | .rdx => BitVec.ofInt 64 q.hold
  | reg => f.cpu.args reg

def invoke (f : Frame) (v : Int) (q : Request) : Xeno.Stop :=
  Xeno.execute Xeno.text {f.cpu with args := arguments f v q, stack := f.ra :: f.stack, skip := 0}

private theorem freeCompact (r : Nat) (xs : List Loan) :
    (∀ a ∈ xs, a.root ≠ r) ↔ slot r (compact xs) = 0 := by
  induction xs with
  | nil => simp [compact, slot]
  | cons a rest ih =>
    rw [List.forall_mem_cons, ih, compact, hold]
    split
    · simp [freeSlot]
    · rename_i occupied
      by_cases eq : a.root = r
      · rw [eq] at occupied
        simp [occupied]
      · simp [eq]

private theorem decision (f : Frame) (q : Request) (valid : q.valid l)
    (h : Represents l m loans) :
    ∃ v, invoke f (m (l.local q.root + 4)) q = .returned v f.ra f.stack ∧
      (v.toInt = -1 ↔ conflicts q.loan loans = true) ∧
      (v.toInt = 1 ↔ q.hold ≠ 0 ∧ slot q.root (compact loans) = 0) := by
  let args := arguments f (m (l.local q.root + 4)) q
  have slotInput : (args .rdi).toInt = slot q.loan.root (compact loans) := by
    change (BitVec.ofInt 64 _).toInt = slot q.root _
    rw [h.2.slots q.root valid.1]
    obtain ⟨low, high⟩ := signedSlot q.root h.2.links
    exact BitVec.toInt_ofInt_eq_self (by decide) (by omega) high
  have request : (args .rsi).toInt ≠ 0 ↔ q.loan.exclusive = true := by
    cases req : q.exclusive <;> simp [args, arguments, req, Request.loan]
  have holdInput : (args .rdx).toInt = (q.hold : Int) := by
    have := valid.2
    exact BitVec.toInt_ofInt_eq_self (by decide) (by omega) (by omega)
  obtain ⟨v, ret, conflict, install, _⟩ :=
    loanDecision q.loan loans h.1 args f.cpu f.ra f.stack slotInput request
  refine ⟨v, ret, conflict, ?_⟩
  rw [install, holdInput]
  exact and_congr (by omega) (freeCompact q.root loans)

inductive Result (α : Type) where
  | ok (state : α)
  | conflict (pos : Nat)
  | fault

inductive Agrees (l : Layout) : Result Memory → Result (List Loan) → Prop
  | ok {m xs} : Represents l m xs → Agrees l (.ok m) (.ok xs)
  | conflict {pos} : Agrees l (.conflict pos) (.conflict pos)

def reference (q : Request) (xs : List Loan) : Result (List Loan) :=
  if conflicts q.loan xs then .conflict q.pos else .ok (if q.hold = 0 then xs else q.loan :: xs)

def record (l : Layout) (f : Frame) (q : Request) (m : Memory) (out : Xeno.Stop) :
    Result Memory :=
  let i := l.local q.root
  match out with
  | .returned v ra stack =>
    if ra ≠ f.ra ∨ stack ≠ f.stack then .fault
    else if v.toInt = -1 then .conflict q.pos
    else if v.toInt = 1 then .ok (install m i q.signed)
    else .ok m
  | _ => .fault

def access (l : Layout) (f : Frame) (q : Request) (m : Memory) : Result Memory :=
  record l f q m (invoke f (m (l.local q.root + 4)) q)

-- A rejection carries the first conflicting request’s source byte. A fault
-- or corrupted return stack cannot count as a corresponding rejection.
theorem accessRefines (f : Frame) (q : Request) (valid : q.valid l)
    (h : Represents l m loans) :
    Agrees l (access l f q m) (reference q loans) := by
  obtain ⟨v, ret, conflict, installs⟩ := decision f q valid h
  unfold access
  rw [ret]
  simp only [record, ne_eq, not_true_eq_false, or_self, if_false,
    reference, conflict, installs]
  cases denied : conflicts q.loan loans
  · by_cases zero : q.hold = 0
    · simpa [zero] using Agrees.ok h
    · have compatible : Compatible (q.loan :: loans) := ⟨h.1, denied⟩
      by_cases free : slot q.root (compact loans) = 0
      · have fits : q.loan.stamp + 1 < 2^63 := by
          have := valid.2
          simp only [Request.loan]
          omega
        have next := installStores h.2 q.loan valid.1 fits free
        simp [zero, free, signedCode q valid.2 zero]
        refine Agrees.ok ⟨compatible, ?_⟩
        rw [compact, hold, show q.loan.root = q.root from rfl, if_pos free]
        exact next
      · simp [zero, free]
        refine Agrees.ok ⟨compatible, ?_⟩
        rw [compact, hold, show q.loan.root = q.root from rfl, if_neg free]
        exact h.2
  · simp
    exact Agrees.conflict

-- Erasing the current root leaves enough distinct locals for the tail.
private theorem chainLength (links : Links l m chain) :
    chain.length ≤ l.count := by
  suffices aux : ∀ available : List Nat, (∀ r, r < l.count → r ∈ available) →
      chain.length ≤ available.length by
    simpa using aux (List.range l.count) (by simp)
  have bound (xs : List Loan) (valid : Links l m xs) (free : List Nat)
      (covers : ∀ a ∈ xs, a.root ∈ free) : xs.length ≤ free.length := by
    induction xs generalizing free with
    | nil => simp
    | cons a rest ih =>
      obtain ⟨_, _, distinct, _, tail⟩ := valid
      have member := covers a (by simp)
      have available := ih tail (free.erase a.root) (by
        intro b mem
        rw [List.mem_erase_of_ne ((freeSlot _ _).mp distinct b mem)]
        exact covers b (by simp [mem]))
      rw [List.length_erase_of_mem member] at available
      have := List.length_pos_of_mem member
      simp only [List.length_cons]
      omega
  intro available all
  apply bound chain links available
  clear bound
  induction chain with
  | nil => simp
  | cons a rest ih =>
    obtain ⟨ok, _, _, _, tail⟩ := links
    exact List.forall_mem_cons.mpr ⟨all a.root ok, ih tail⟩

def pop (m : Memory) (i : Nat) : Memory :=
  let cleared := write m (i + 4) 0
  write cleared 6 (cleared (i + 6))

private theorem popStores {a : Loan} (h : Stores l m (a :: chain)) :
    Stores l (pop m (l.local a.root)) chain := by
  obtain ⟨_, _, free, previous, tail⟩ := h.links
  have := l.header
  constructor
  · simpa [pop, write] using previous
  · intro r ok
    have was := h.slots r ok
    rw [slot] at was
    simp only [pop, write, Layout.local] at was ⊢
    by_cases same : a.root = r
    · subst r
      simp [free]
      omega
    · simp [same] at was
      repeat' split
      all_goals first | exact was | omega
  · apply keepLinks tail
    intro b _
    simp only [pop, write, Layout.local]
    repeat' split
    all_goals first | rfl | omega

-- Fuel and the address check expose malformed chains as failures. Neither
-- the reference loan list nor its length is an input to this traversal.
def walk (l : Layout) (first : Nat) : Nat → Memory → Option Memory
  | 0, m => if m 6 < 0 then some m else none
  | fuel + 1, m =>
    if m 6 < 0 then some m else
      let i := (m 6).toNat
      if i + 6 ≥ l.base + 11 * l.count then none else
        let loan := m (i + 4)
        if word (-(first : Int)) < loan ∧ loan < word first then some m
        else walk l first fuel (pop m i)

private theorem walkStores (first : Nat) (fits : first < 2^63) (h : Stores l m chain)
    (fuel : Nat) (enough : chain.length ≤ fuel) :
    ∃ out, walk l first fuel m = some out ∧ Stores l out (release first chain) := by
  induction chain generalizing fuel m with
  | nil =>
    refine ⟨m, ?_, h⟩
    cases fuel <;> simp [walk, h.head, top]
  | cons a rest ih =>
    cases fuel with
    | zero => simp at enough
    | succ n =>
      have ok := h.links.1
      have addr := (localBounds _ ok).2.1
      have cell : m (l.local a.root + 4) = code a := by rw [h.slots a.root ok, slot, if_pos rfl]
      rw [walk, release]
      have nonneg : ¬ (l.local a.root : Int) < 0 := by omega
      have safe : ¬ l.local a.root + 6 ≥ l.base + 11 * l.count := by omega
      simp only [h.head, top, nonneg, Int.toNat_ofNat, safe, if_false, cell,
        (noWrap first fits).1, (noWrap first fits).2]
      split
      · exact ⟨m, rfl, h⟩
      · exact ih (popStores h) n (by simpa using enough)

theorem releaseRefines (first : Nat) (fits : first < 2^63) (h : Stores l m chain) :
    ∃ out, walk l first l.count m = some out ∧ Stores l out (release first chain) :=
  walkStores first fits h _ (chainLength h.links)

def Older (loans : List Loan) (first : Nat) : Prop :=
  ∀ a ∈ loans, a.stamp + 1 < first

def Newer (loans : List Loan) (first : Nat) : Prop :=
  ∀ a ∈ loans, first ≤ a.stamp + 1

theorem callRestores (first : Nat) (fits : first < 2^63) (prior recent : List Loan)
    (older : Older prior first) (newer : Newer recent first)
    (h : Represents l m (recent ++ prior)) :
    ∃ out, walk l first l.count m = some out ∧ Represents l out prior := by
  have compatible : Compatible prior := by
    have ok := h.1
    clear h newer
    induction recent with
    | nil => exact ok
    | cons _ _ ih => exact ih ok.1
  obtain ⟨out, done, stored⟩ := releaseRefines first fits h.2
  rw [releaseRestores prior recent first
    (fun a ha => by have := older a ha; omega)
    (fun a ha => by have := newer a ha; omega)] at stored
  exact ⟨out, done, compatible, stored⟩

-- Frames and requests are chronological. A scope includes the remaining
-- accesses after the call. Its caller may reuse the same id once it exits.
inductive Trace where
  | done
  | visit (f : Frame) (q : Request) (rest : Trace)
  | scope (first : Nat) (body rest : Trace)

def Ordered (l : Layout) (lower : Nat) : Trace → Prop
  | .done => True
  | .visit _ q rest => q.valid l ∧ (q.hold = 0 ∨ lower ≤ q.hold) ∧
      Ordered l (max lower (q.hold + 1)) rest
  | .scope first body rest =>
      0 < first ∧ first < 2^63 ∧ lower ≤ first ∧ Ordered l first body ∧ Ordered l lower rest

def Result.bind {α : Type} : Result α → (α → Result α) → Result α
  | .ok next, f => f next
  | .conflict pos, _ => .conflict pos
  | .fault, _ => .fault

def machine (l : Layout) : Trace → Memory → Result Memory
  | .done, m => .ok m
  | .visit f q rest, m => (access l f q m).bind (machine l rest)
  | .scope first body rest, m =>
    (machine l body m).bind fun inner =>
      match walk l first l.count inner with
      | some out => machine l rest out
      | none => .fault

-- The uncompressed reference stack is truncated on scope exit. It does
-- not inspect temporary numbers when deciding which loans to discard.
def spec : Trace → List Loan → Result (List Loan)
  | .done, xs => .ok xs
  | .visit _ q rest, xs => (reference q xs).bind (spec rest)
  | .scope _ body rest, xs => (spec body xs).bind fun _ => spec rest xs

private theorem specExtends {t : Trace} {lower : Nat} (order : Ordered l lower t)
    (prior final : List Loan) (passed : spec t prior = .ok final) :
    ∃ recent, final = recent ++ prior ∧ Newer recent lower := by
  induction t generalizing lower prior with
  | done =>
    simp [spec] at passed
    exact ⟨[], passed.symm, by simp [Newer]⟩
  | visit _ q rest ih =>
    obtain ⟨_, fresh, next⟩ := order
    simp only [spec, reference] at passed
    split at passed
    · contradiction
    simp only [Result.bind] at passed
    obtain ⟨recent, eq, active⟩ := ih next _ passed
    have also : Newer recent lower := fun a mem => Nat.le_trans (Nat.le_max_left _ _) (active a mem)
    split at eq
    · exact ⟨recent, eq, also⟩
    · refine ⟨recent ++ [q.loan], by simpa using eq, ?_⟩
      intro a mem
      rcases List.mem_append.mp mem with old | last
      · exact also _ old
      · simp only [List.mem_singleton] at last
        subst a
        simp only [Request.loan]
        omega
  | scope _ body rest _ ih =>
    cases inner : spec body prior <;> simp [spec, inner, Result.bind] at passed
    exact ih order.2.2.2.2 prior passed

private theorem bindAgree {cm : Result Memory} {xs : Result (List Loan)}
    {f : Memory → Result Memory} {g : List Loan → Result (List Loan)}
    (agree : Agrees l cm xs)
    (step : ∀ m loans, xs = .ok loans → Represents l m loans → Agrees l (f m) (g loans)) :
    Agrees l (cm.bind f) (xs.bind g) := by
  cases agree with
  | conflict => exact Agrees.conflict
  | ok h => exact step _ _ rfl h

theorem traceRefines (t : Trace) (lower : Nat) (order : Ordered l lower t)
    (h : Represents l m loans) (prior : Older loans lower) :
    Agrees l (machine l t m) (spec t loans) := by
  induction t generalizing m loans lower with
  | done => exact Agrees.ok h
  | visit f q rest ih =>
    obtain ⟨valid, _, next⟩ := order
    rw [machine, spec]
    apply bindAgree (accessRefines f q valid h)
    intro inner stack ok stores
    apply ih _ next stores
    simp only [reference] at ok
    split at ok
    · contradiction
    split at ok <;> cases ok
    · exact fun a mem => Nat.lt_of_lt_of_le (prior a mem) (Nat.le_max_left _ _)
    · intro a mem
      rcases List.mem_cons.mp mem with same | prev
      · subst a
        simp only [Request.loan]
        omega
      · exact Nat.lt_of_lt_of_le (prior a prev) (Nat.le_max_left _ _)
  | scope first body rest ihBody ihRest =>
    obtain ⟨_, fits, newer, entry, after⟩ := order
    have before : Older loans first := fun a mem => Nat.lt_of_lt_of_le (prior a mem) newer
    rw [machine, spec]
    apply bindAgree (ihBody _ entry h before)
    intro inner stack returned stores
    obtain ⟨recent, rfl, added⟩ := specExtends entry loans stack returned
    obtain ⟨out, done, restored⟩ := callRestores first fits loans recent before added stores
    rw [done]
    exact ihRest _ after restored prior

-- n counts nonzero temporaries. next_temp does not advance the counter.
def next (n : Nat) := (n + 1) * 0x100000000
def Room (n : Nat) := n * 0x100000000 < 0x7fffffff00000000

-- The grammar supplies the real counter progression, including nonloan
-- temporaries and a window that reuses its id after checking endpoints.
-- No successful decisions or relations between active slots are assumed.
inductive Numbered (l : Layout) : Nat → Trace → Nat → Prop where
  | done : Numbered l n .done n
  | skip : Room n → Numbered l (n + 1) t stop → Numbered l n t stop
  | check : r < l.count → Numbered l n t stop →
      Numbered l n (.visit f ⟨r, w, 0, pos⟩ t) stop
  | loan : r < l.count → Room n → 0 < ty → ty < 0x100000000 →
      Numbered l (n + 1) t stop →
      Numbered l n (.visit f ⟨r, w, next n + ty, pos⟩ t) stop
  | call : Room n → Numbered l n body k → Numbered l k t stop →
      Numbered l n (.scope (next n) body t) stop
  | guard : r < l.count → Room n → 0 < ty → ty < 0x100000000 →
      Numbered l (n + 1) body k → Numbered l k t stop →
      Numbered l n (.scope (next n + ty) (.visit f ⟨r, false, next n + ty, pos⟩ body) t) stop
  | view : r < l.count → Room n → 0 < ty → ty < 0x100000000 →
      Numbered l (n + 1) body k → Numbered l k t stop →
      Numbered l n (.scope (next n + ty)
        (.visit f ⟨r, false, next n + ty, pos⟩ body) (.visit g ⟨r, w, next n + ty, pos⟩ t)) stop

private theorem freshBound {n ty : Nat} (room : Room n) (fits : ty < 0x100000000) :
    0 < next n ∧ next n + ty < 2^63 ∧ next n + ty + 1 ≤ next (n + 1) := by
  have bounds := temporaryOrder n 0 ty room (by decide) fits
  simp only [next]
  dsimp at bounds
  omega

private theorem numberedOrder {n stop : Nat} {t : Trace} (used : Numbered l n t stop) :
    n ≤ stop ∧ ∀ lower ≤ next n, Ordered l lower t := by
  induction used with
  | done => exact ⟨Nat.le_refl _, fun _ _ => trivial⟩
  | skip _ _ ih =>
    refine ⟨by omega, fun lower bound => ih.2 _ ?_⟩
    unfold next at *
    omega
  | check valid _ ih =>
    refine ⟨ih.1, fun lower bound => ⟨⟨valid, by change 0 < 2^63; decide⟩, Or.inl rfl, ih.2 _ ?_⟩⟩
    simp only [next] at *
    omega
  | loan valid room _ fits _ ih =>
    have limit := freshBound room fits
    refine ⟨by omega, fun lower bound => ⟨⟨valid, limit.2.1⟩, Or.inr ?_, ih.2 _ ?_⟩⟩
    all_goals simp only [Request.hold] <;> omega
  | call room _ _ body rest =>
    have limit := freshBound room (show 0 < 0x100000000 by decide)
    refine ⟨by omega, fun lower bound =>
      ⟨limit.1, by omega, bound, body.2 _ (Nat.le_refl _), rest.2 _ ?_⟩⟩
    unfold next at *
    omega
  | guard valid room _ fits _ _ body rest =>
    have limit := freshBound room fits
    refine ⟨by omega, fun lower bound => ⟨by omega, limit.2.1, by omega,
      ⟨⟨valid, limit.2.1⟩, Or.inr (Nat.le_refl _), body.2 _ ?_⟩, rest.2 _ ?_⟩⟩
    all_goals simp only [next] at * <;> omega
  | view valid room _ fits _ _ body rest =>
    have limit := freshBound room fits
    refine ⟨by omega, fun lower bound => ⟨by omega, limit.2.1, by omega,
      ⟨⟨valid, limit.2.1⟩, Or.inr (Nat.le_refl _), body.2 _ ?_⟩,
      ⟨⟨valid, limit.2.1⟩, Or.inr ?_, rest.2 _ ?_⟩⟩⟩
    all_goals simp only [next] at * <;> omega

theorem numberedRefines {t : Trace} {start stop : Nat}
    (used : Numbered l start t stop) (head : m 6 = -1)
    (empty : ∀ r, r < l.count → m (l.local r + 4) = 0) :
    Agrees l (machine l t m) (spec t []) :=
  traceRefines t 0 ((numberedOrder used).2 0 (Nat.zero_le _))
    (initial head empty) (by simp [Older])

-- A shared loan on a root already held for reading keeps the original
-- mark and next pointer, including when the new temporary is newer.
theorem sharedKeeps (f : Frame) (q : Request) (valid : q.valid l)
    (h : Represents l m loans) (read : q.exclusive = false)
    (active : 0 < m (l.local q.root + 4)) :
    access l f q m = .ok m ∧ conflicts q.loan loans = false := by
  rw [h.2.slots q.root valid.1] at active
  have permitted : conflicts q.loan loans = false := by
    rw [← conflictsAgree _ _ h.1]
    simp [blocked, Request.loan, read, show ¬slot q.root (compact loans) < 0 by omega]
  obtain ⟨v, ret, conflict, installs⟩ := decision f q valid h
  refine ⟨?_, permitted⟩
  unfold access
  rw [ret]
  simp only [record, ne_eq, not_true_eq_false, or_self, if_false, conflict, permitted,
    installs, show ¬slot q.root (compact loans) = 0 by omega, and_false,
    Bool.false_eq_true]

end Borrow.Chain
