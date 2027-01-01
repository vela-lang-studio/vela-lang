use super::{Builtin, Diagnostic, Expr, Kind, Proof, State, Ty};

// Valid indices are nonnegative, so -1 can store the length of each array snapshot.
pub(super) const LENGTH: &str = "#xffffffffffffffff";

impl Proof<'_> {
    pub(super) fn builtin(
        &mut self,
        state: &mut State,
        op: Builtin,
        args: &[Expr],
        pos: usize,
    ) -> Result<String, Diagnostic> {
        match op {
            Builtin::VecNew => {
                let data = self.fresh(Ty::Vector);
                Ok(self.bind(
                    Ty::Vector,
                    format!("(store {data} {LENGTH} #x0000000000000000)"),
                ))
            }
            Builtin::VecLen
            | Builtin::VecGet
            | Builtin::VecSet
            | Builtin::VecPush
            | Builtin::VecPop => {
                let Kind::Borrow(id) = args[0].kind else {
                    return Err(Diagnostic::new(pos, "unsupported vector borrow"));
                };
                let data = self.expr(state, &args[0])?;
                let len = self.bind(Ty::I64, format!("(select {data} {LENGTH})"));
                if op == Builtin::VecLen {
                    return Ok(len);
                }
                if op == Builtin::VecPop {
                    self.arithmetic(
                        state,
                        pos,
                        "cannot pop an empty vector",
                        &format!("(bvsgt {len} #x0000000000000000)"),
                    );
                    let last = self.bind(Ty::I64, format!("(bvsub {len} #x0000000000000001)"));
                    state.locals[id] =
                        self.bind(Ty::Vector, format!("(store {data} {LENGTH} {last})"));
                    return Ok(self.bind(Ty::I64, format!("(select {data} {last})")));
                }
                let arg = self.expr(state, &args[1])?;
                if matches!(op, Builtin::VecGet | Builtin::VecSet) {
                    let value = args.get(2).map(|v| self.expr(state, v)).transpose()?;
                    self.arithmetic(
                        state,
                        pos,
                        "vector index out of bounds",
                        &format!("(bvult {arg} {len})"),
                    );
                    if let Some(value) = value {
                        state.locals[id] =
                            self.bind(Ty::Vector, format!("(store {data} {arg} {value})"));
                        return Ok(String::new());
                    }
                    return Ok(self.bind(Ty::I64, format!("(select {data} {arg})")));
                }
                self.arithmetic(
                    state,
                    pos,
                    "vector length overflow",
                    &format!("(bvult {len} #x7fffffffffffffff)"),
                );
                state.locals[id] = self.bind(Ty::Vector, format!("(store (store {data} {len} {arg}) {LENGTH} (bvadd {len} #x0000000000000001))"));
                Ok(String::new())
            }
            _ => Err(Diagnostic::new(
                pos,
                "unsupported operation in verification",
            )),
        }
    }
}
