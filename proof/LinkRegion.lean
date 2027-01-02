by
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  have diff (x y : Word) (lo : 0 ≤ y.toInt) (hi : y.toInt ≤ x.toInt) :
      ∃ d, checked (x.toInt - y.toInt) = some d ∧ d.toInt = x.toInt - y.toInt := by
    have high := BitVec.toInt_lt (x := x)
    have bound : -2^63 ≤ x.toInt - y.toInt ∧ x.toInt - y.toInt < 2^63 := by omega
    exact ⟨BitVec.ofInt 64 _, if_pos bound, (signFits _).mpr bound⟩
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval, Bin.math, zero]
    constructor
    · intro v
      rcases Classical.em (v.toInt = -1) with bad | good
      · rcases Classical.em ((a .rsi).toInt < 0) with negative | lo
        · simp [bad, negative]
        rcases Classical.em ((a .rdi).toInt < (a .rsi).toInt) with large | hi
        · simp [bad, lo, large, zero]
        obtain ⟨n, safe, exactDiff⟩ := diff (a .rdi) (a .rsi) (by omega) (by omega)
        rcases Classical.em ((a .rdx).toInt < 0) with sign | sign <;>
          simp [bad, lo, hi, safe, sign, zero] <;> split <;> simp
      · rcases Classical.em ((a .rsi).toInt < 0) with negative | lo
        · simp [good, negative]
        rcases Classical.em ((a .rsi).toInt ≤ v.toInt) with hi | large
        · obtain ⟨n, safe, exactDiff⟩ := diff v (a .rsi) (by omega) hi
          rcases Classical.em (v.toInt ≤ (a .rdi).toInt) with order | order <;>
            simp [good, lo, hi, safe, order, zero] <;> split <;> simp
        · simp [good, lo, large]
    · rcases Classical.em ((a .rsi).toInt < 0) with negative | lo
      · simp [negative]
      rcases Classical.em ((a .rsi).toInt ≤ (a .rdi).toInt) with hi | large
      · obtain ⟨n, safe, exactDiff⟩ := diff (a .rdi) (a .rsi) (by omega) hi
        have limit : ¬ (a .rdi).toInt < (a .rsi).toInt := by omega
        rcases Classical.em ((a .rdx).toInt < 0) with negative | nonneg
        · simp [lo, hi, negative, limit, zero]
        rcases Classical.em ((a .rdx).toInt ≤ n.toInt) with fit | excess
        · have sum : -2^63 ≤ (a .rsi).toInt + (a .rdx).toInt ∧
              (a .rsi).toInt + (a .rdx).toInt < 2^63 := by
            have upper := BitVec.toInt_lt (x := a .rdi)
            omega
          have result := (signFits _).mpr sum
          have add : checked ((a .rsi).toInt + (a .rdx).toInt) =
              some (BitVec.ofInt 64 ((a .rsi).toInt + (a .rdx).toInt)) := if_pos sum
          have first : ¬ (a .rsi).toInt + (a .rdx).toInt = -1 := by omega
          have last : (a .rsi).toInt + (a .rdx).toInt ≤ (a .rdi).toInt := by omega
          have grows : ¬ (a .rsi).toInt + (a .rdx).toInt < (a .rsi).toInt := by omega
          have len : checked (a .rdx).toInt = some (a .rdx) := by
            simp [checked, BitVec.le_toInt, BitVec.toInt_lt]
            have bound := BitVec.toInt_lt (x := a .rdx)
            omega
          have cancel : (a .rsi).toInt + (a .rdx).toInt - (a .rsi).toInt = (a .rdx).toInt := by omega
          simp [lo, hi, nonneg, safe, fit, zero, add, result, first, last, grows, cancel, len]
        · have large : n.toInt < (a .rdx).toInt := by omega
          simp [lo, hi, nonneg, limit, safe, large, excess, zero]
      · have gt : (a .rdi).toInt < (a .rsi).toInt := by omega
        simp [lo, large, gt]
