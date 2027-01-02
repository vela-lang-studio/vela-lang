namespace Borrow.Adapter

theorem linkedFits : Loaded linked := by
  exact ⟨rfl, rfl, by decide +kernel, by decide +kernel⟩

theorem linkedCorrect : Correct linked := result linked linkedFits

theorem linkedDecision : Checks linked := decision linked linkedFits

theorem linkedSites : Sites linked sites := by decide +kernel

theorem linkedInputs (s : Site) (found : s ∈ sites) (f : Caller) :
    DeliversAt linked s f (ResultOf f.active f.exclusive f.hold) := by
  have same : ResultOf f.active f.request f.hold = ResultOf f.active f.exclusive f.hold := by
    funext v
    simp only [ResultOf, f.requested]
  rw [← same]
  exact siteCall linked s (linkedSites.2.2 s found).1 f _ (linkedCorrect f.active f.request f.hold)

theorem linkedAccess (s : Site) (found : s ∈ sites) (f : Caller) (q : Loan) (xs : List Loan)
    (compatible : Compatible xs) (present : f.active.toInt = slot q.root (compact xs))
    (decoded : f.exclusive.toInt ≠ 0 ↔ q.exclusive = true) :
    DeliversAt linked s f (DecisionOf q xs f.hold) := by
  apply siteCall linked s (linkedSites.2.2 s found).1 f
  apply linkedDecision q xs f.active f.request f.hold compatible present
  exact f.requested.trans decoded

end Borrow.Adapter

#print axioms Borrow.Adapter.linkedFits
#print axioms Borrow.Adapter.forwardArguments
#print axioms Borrow.Adapter.adapterArguments
#print axioms Borrow.Adapter.returns
#print axioms Borrow.Adapter.adapterCall
#print axioms Borrow.Adapter.route
#print axioms Borrow.Adapter.stackLimit
#print axioms Borrow.Adapter.linkedCorrect
#print axioms Borrow.Adapter.linkedDecision
#print axioms Borrow.Adapter.linkedSites
#print axioms Borrow.Adapter.siteArguments
#print axioms Borrow.Adapter.siteCall
#print axioms Borrow.Adapter.linkedAccess
#print axioms Borrow.Adapter.linkedInputs
