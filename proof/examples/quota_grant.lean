by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    have hi := BitVec.toInt_lt (x := a .rdi)
    have entry : conditions a old subject.pre =
        some (decide (0 ≤ (a .rdi).toInt ∧ 0 ≤ (a .rsi).toInt)) := by
      simp [subject, conditions, eval, Op.eval, CC.eval, zero]
      split
      · have bad : ¬ 0 ≤ (a .rdi).toInt := by omega
        simp [bad]
      · have good : 0 ≤ (a .rdi).toInt := by omega
        split
        · have bad : ¬ 0 ≤ (a .rsi).toInt := by omega
          simp [bad]
        · have ok : 0 ≤ (a .rsi).toInt := by omega
          simp [good, ok]
    rw [entry]
    constructor
    · simp
    · intro pre
      simp at pre
      have post (v : Word) : conditions a v subject.post = some (decide
          (v.toInt ≤ (a .rdi).toInt ∧ v.toInt ≤ (a .rsi).toInt ∧
            (v.toInt = (a .rdi).toInt ∨ v.toInt = (a .rsi).toInt))) := by
        simp [subject, conditions, eval, Op.eval, CC.eval, zero]
        split
        · have bad : ¬ v.toInt ≤ (a .rdi).toInt := by omega
          simp [bad]
        · have le : v.toInt ≤ (a .rdi).toInt := by omega
          split
          · have bad : ¬ v.toInt ≤ (a .rsi).toInt := by omega
            simp [bad]
          · have ok : v.toInt ≤ (a .rsi).toInt := by omega
            have ways : v.toInt = (a .rdi).toInt ∨ ¬ v.toInt = (a .rdi).toInt := by omega
            rcases ways with eq | ne
            · simp [le, ok, eq]
              omega
            · simp [le, ok, ne, zero]
              split <;> simp_all
      constructor
      · intro v
        simp [post]
      · have head (g p : Word) (n : Nat) :
            Loop.Visit subject a old (g, p) n ↔
              0 ≤ g.toInt ∧ g.toInt ≤ (a .rsi).toInt ∧ g.toInt ≤ (a .rdi).toInt ∧
              (g.toInt = (a .rsi).toInt ∨ p.toInt = (a .rdi).toInt - g.toInt) ∧
              p.toInt = (n : Int) := by
          simp [Loop.Visit, Loop.single, update, subject, conditions, eval, Op.eval,
            Bin.math, CC.eval, zero]
          have signs : g.toInt < 0 ∨ 0 ≤ g.toInt := by omega
          rcases signs with neg | good
          · have bad : ¬ 0 ≤ g.toInt := by omega
            simp [neg, bad]
          · have nn : ¬ g.toInt < 0 := by omega
            simp [nn, zero]
            split
            · simp
              omega
            split
            · simp
              omega
            split
            · simp
              omega
            have fits : -2^63 ≤ (a .rdi).toInt - g.toInt ∧
                (a .rdi).toInt - g.toInt < 2^63 := by omega
            have val := (signFits _).mpr fits
            have casesG : g.toInt = (a .rsi).toInt ∨ ¬ g.toInt = (a .rsi).toInt := by omega
            rcases casesG with eq | ne
            · simp [eq]
              omega
            · simp only [if_neg ne, checked, if_pos fits, Option.bind, val]
              simp [zero, ne]
              omega
        constructor
        · refine ⟨((0 : Word), a .rdi), (a .rdi).toInt.toNat, rfl, (head _ _ _).mpr ?_⟩
          simp
          omega
        · intro state rank valid
          obtain ⟨g, p⟩ := state
          obtain ⟨lo, cap, req, rest, rankEq⟩ := (head g p rank).mp valid
          simp [subject, Loop.single, update, eval, Op.eval, Bin.math, CC.eval, zero]

          split
          · change conditions a g subject.post = some true
            rw [post]
            simp
            omega
          · have flag : (a .rsi).toInt ≤ g.toInt ∨ ¬ (a .rsi).toInt ≤ g.toInt := by omega
            rcases flag with full | space
            · refine ⟨g, 0, ?_, 0, (head _ _ _).mpr ?_, by omega⟩
              · simp [full]
              · simp
                omega
            · have incOK : -2^63 ≤ g.toInt + 1 ∧ g.toInt + 1 < 2^63 := by omega
              have remOK : -2^63 ≤ (a .rdi).toInt - (g.toInt + 1) ∧
                  (a .rdi).toInt - (g.toInt + 1) < 2^63 := by omega
              have inc := (signFits _).mpr incOK
              have diff := (signFits _).mpr remOK
              refine ⟨BitVec.ofInt 64 (g.toInt + 1),
                BitVec.ofInt 64 ((a .rdi).toInt - (g.toInt + 1)), ?_,
                rank - 1, (head _ _ _).mpr ?_, by omega⟩
              · simp only [if_neg space, checked, if_pos incOK, Option.bind, inc, if_pos remOK]
              · rw [inc, diff]
                omega
