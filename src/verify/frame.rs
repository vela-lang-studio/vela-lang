//! A write range limits the effects of one exclusive parameter for the whole call.
use super::{Diagnostic, Function, Proof, State, Ty, sequence::length};

#[derive(Clone)]
pub(super) struct Range {
    param: usize,
    start: String,
    end: String,
}

impl Range {
    fn contains(&self, index: &str) -> String {
        format!(
            "(and (bvule {} {index}) (bvult {index} {}))",
            self.start, self.end
        )
    }

    fn covers(&self, other: &Range) -> String {
        let (lo, hi) = (&other.start, &other.end);
        format!(
            "(or (= {lo} {hi}) (and (bvule {} {lo}) (bvule {hi} {})))",
            self.start, self.end
        )
    }
}

impl State {
    fn range(&self, id: usize) -> Option<&Range> {
        self.ranges.iter().find(|r| r.param == id)
    }
}

impl Proof<'_> {
    pub(super) fn ranges(&mut self, state: &mut State, f: &Function) -> Result<(), Diagnostic> {
        for r in &f.modifies {
            let start = self.expr(state, &r.start)?;
            let end = self.expr(state, &r.end)?;
            let length = length(&state.locals[r.param], Ty::Exclusive);
            // The length is a nonnegative i64. Unsigned upper bounds exclude negatives.
            self.prove(
                state,
                r.pos,
                "invalid modifies range",
                &format!("(and (bvule {start} {end}) (bvule {end} {length}))"),
            );
            state.ranges.push(Range {
                param: r.param,
                start,
                end,
            });
        }
        Ok(())
    }

    pub(super) fn check_write(
        &mut self,
        state: &State,
        id: usize,
        pos: usize,
        index: Option<&str>,
    ) {
        if let Some(range) = state.range(id) {
            let valid = index
                .map(|i| range.contains(i))
                .unwrap_or_else(|| "false".into());
            self.prove(state, pos, "write outside modifies range", &valid);
        }
    }

    pub(super) fn check_forwarding(
        &mut self,
        caller: &State,
        slot: usize,
        callee: &State,
        param: usize,
        pos: usize,
    ) {
        if let Some(outer) = caller.range(slot) {
            let valid = callee
                .range(param)
                .map(|inner| outer.covers(inner))
                .unwrap_or_else(|| "false".into());
            self.prove(callee, pos, "call outside modifies range", &valid);
        }
    }

    pub(super) fn freshen(&mut self, state: &mut State, id: usize, ty: Ty) {
        let unknown = self.fresh(ty);
        // A loop or a returning callee may change any element inside the
        // interval. The length and every other index keep the old version.
        state.locals[id] = if let Some(range) = state.range(id) {
            self.vector(
                &length(&state.locals[id], ty),
                format!(
                    "(ite {} ({unknown} i) ({} i))",
                    range.contains("i"),
                    state.locals[id]
                ),
            )
        } else {
            unknown
        };
    }
}
