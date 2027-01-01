//! A write range limits the effects of one exclusive parameter for the whole call.
use super::{
    Diagnostic, Expr, Function, Kind, Proof, State, Ty, View, calls, records, scalar::literal,
    sequence::length,
};

pub(super) struct Output<'a> {
    param: usize,
    slot: usize,
    ty: Ty,
    // Keep the already evaluated lower bound. It may have had effects.
    source: Option<(&'a View, String)>,
}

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
            let length = length(&state.locals[r.param], f.locals[r.param].ty);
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

    pub(super) fn arguments<'a>(
        &mut self,
        state: &mut State,
        f: &Function,
        args: &'a [Expr],
    ) -> Result<(Vec<String>, Vec<Output<'a>>), Diagnostic> {
        let mut locals = Vec::with_capacity(args.len());
        let mut outputs = Vec::new();
        for (param, arg) in args.iter().enumerate() {
            let Some(slot) = calls::write_slot(f, param, arg) else {
                locals.push(self.expr(state, arg)?);
                continue;
            };
            let source = if let Kind::View(view) = &arg.kind {
                let (data, start) = self.view(state, view, arg.pos)?;
                locals.push(data);
                Some((view.as_ref(), start))
            } else {
                locals.push(self.expr(state, arg)?);
                None
            };
            outputs.push(Output {
                slot,
                param,
                ty: arg.ty,
                source,
            });
        }
        Ok((locals, outputs))
    }

    // An unrestricted slice still has fixed extent. A vector may instead resize.
    fn forwarded(callee: &State, param: usize, ty: Ty, start: &str) -> Option<Range> {
        if let Some(inner) = callee.range(param) {
            Some(Range {
                param,
                start: format!("(bvadd {start} {})", inner.start),
                end: format!("(bvadd {start} {})", inner.end),
            })
        } else if matches!(ty, Ty::Slice(_)) {
            let len = length(&callee.locals[param], ty);
            Some(Range {
                param,
                start: start.into(),
                end: format!("(bvadd {start} {len})"),
            })
        } else {
            None
        }
    }

    pub(super) fn write_back(
        &mut self,
        caller: &mut State,
        callee: &mut State,
        outputs: Vec<Output<'_>>,
        pos: usize,
    ) {
        let zero = literal(Ty::I64, 0);
        for Output {
            slot,
            param,
            ty,
            source,
        } in outputs
        {
            let start = source.as_ref().map_or(&zero, |(_, lo)| lo);
            let region = Self::forwarded(callee, param, ty, start);
            if let Some(outer) = caller.range(slot) {
                let valid = region
                    .as_ref()
                    .map(|inner| outer.covers(inner))
                    .unwrap_or_else(|| "false".into());
                self.prove(callee, pos, "call outside modifies range", &valid);
            }
            let Some((view, start)) = source else {
                caller.locals[slot] = callee.locals[param].clone();
                continue;
            };
            let result = &callee.locals[param];
            let len = length(result, ty);
            let original = caller.locals[slot].clone();
            if let Ty::Array(a) = view.base.ty {
                let (_, root, fields) = view.place();
                let mut offset = 0;
                let mut container = root;
                for index in fields {
                    let field = &self.program.record(container).fields[index];
                    offset += field.offset;
                    container = field.ty;
                }
                let old = records::extract(&original, offset, a.size());
                let range = region.expect("slice has fixed extent");
                let new = self.changed_region(a, &old, &range.start, &range.end);
                // The caller sees a packed array while the callee's ensures sees a slice.
                let read = Self::read_at(a, &new, &format!("(bvadd {start} i)"));
                callee.locals[param] = self.sequence(&len, a.element(), read);
                caller.locals[slot] = if let Ty::Record(id) = root {
                    let bytes = self.program.records[id].size;
                    self.bind(
                        root,
                        records::replace(bytes, offset, a.size(), original, new),
                    )
                } else {
                    new
                };
            } else {
                let relative = format!("(bvsub i {start})");
                caller.locals[slot] = self.sequence(
                    &length(&original, ty),
                    ty.sequence_element(),
                    format!("(ite (bvult {relative} {len}) ({result} {relative}) ({original} i))"),
                );
            }
        }
    }

    pub(super) fn freshen(&mut self, state: &mut State, id: usize, ty: Ty) {
        let unknown = self.fresh(ty);
        let original = &state.locals[id];
        let read = if let Some(range) = state.range(id) {
            format!("(ite {} ({unknown} i) ({original} i))", range.contains("i"))
        } else if matches!(ty, Ty::Slice(_)) {
            format!("({unknown} i)")
        } else {
            state.locals[id] = unknown;
            return;
        };
        state.locals[id] = self.sequence(&length(original, ty), ty.sequence_element(), read);
    }
}
