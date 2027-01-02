namespace Borrow.Chain

private def layout : Layout := ⟨53, 3, by decide, by decide⟩

-- add(&a, both(&mut b, &a, &mut c[..c.len()]), take(b))
-- The failing variant moves a instead of b in the last argument.
private def calls (f : Frame) (last : Nat) : Trace :=
  let guard := Trace.scope (next 11 + 0x8000002e)
    (.visit f ⟨2, false, next 11 + 0x8000002e, 423⟩ .done) .done
  let window := Trace.scope (next 10 + 0x9000001e)
    (.visit f ⟨2, false, next 10 + 0x9000001e, 420⟩ guard)
    (.visit f ⟨2, true, next 10 + 0x9000001e, 420⟩ .done)
  let take := Trace.scope (next 14) (.visit f ⟨last, true, 0, 439⟩ .done) .done
  let both := Trace.scope (next 8)
    (.visit f ⟨1, true, next 8 + 0xa000002e, 404⟩
      (.visit f ⟨0, false, next 9 + 0xa000001e, 411⟩ window)) take
  .scope (next 7) (.visit f ⟨0, false, next 7 + 0xa000001e, 395⟩ both) .done

private theorem issued (f : Frame) (r : Nat) (valid : r < layout.count) :
    Numbered layout 7 (calls f r) 17 := by
  unfold calls
  refine .call (k := 16) ?_ (.loan ?_ ?_ ?_ ?_ ?inner) (.skip ?_ .done)
  case' inner =>
    refine .call (k := 13) ?_ ?loans (.skip ?_ (.call (k := 15) ?_
      (.skip ?_ (.check valid .done)) (.skip ?_ .done)))
    case' loans =>
      refine .loan ?_ ?_ ?_ ?_ (.loan ?_ ?_ ?_ ?_ (.view (k := 13) ?_ ?_ ?_ ?_
        (.guard (k := 13) ?_ ?_ ?_ ?_ (.skip ?_ .done) .done) .done))
  all_goals try unfold Room
  all_goals decide

example (f : Frame) (m : Memory) (head : m 6 = -1)
    (clear : ∀ r, r < layout.count → m (layout.local r + 4) = 0) :
    machine layout (calls f 0) m = .conflict 439 ∧
    ∃ out, machine layout (calls f 1) m = .ok out ∧ Represents layout out [] := by
  have denied := numberedRefines (issued f 0 (by decide)) head clear
  have passed := numberedRefines (issued f 1 (by decide)) head clear
  rw [show spec (calls f 0) [] = .conflict 439 from rfl] at denied
  rw [show spec (calls f 1) [] = .ok [] from rfl] at passed
  constructor
  · generalize machine layout (calls f 0) m = rejected at *
    cases denied
    rfl
  · generalize machine layout (calls f 1) m = accepted at *
    cases passed with
    | ok h => exact ⟨_, rfl, h⟩

-- Project the reference stack to the observable fields of this fixture.
-- An inactive slot's previous pointer is intentionally ignored.
private def previous (r : Nat) : List Loan → Int
  | [] => -1
  | a :: rest => if a.root = r then top layout rest else previous r rest

private def snapshot (xs : List Loan) : List Int :=
  let live := compact xs
  [top layout live, slot 0 live, previous 0 live, slot 1 live, previous 1 live,
    slot 2 live, previous 2 live]

private def observe : Trace → List Loan → List Int
  | .done, _ => []
  | .visit _ q rest, xs =>
    [(q.pos : Int), layout.local q.root, if q.exclusive then 1 else 0, q.hold] ++
      match reference q xs with
      | .ok state => snapshot state ++ observe rest state
      | _ => []
  | .scope first body rest, xs =>
    observe body xs ++
      match spec body xs with
      | .ok _ => [-(first : Int)] ++ snapshot xs ++ observe rest xs
      | _ => []

def expected (f : Frame) (last : Nat) : List Int := observe (calls f last) []

end Borrow.Chain
