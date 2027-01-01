use super::{Builtin, Diagnostic, Expr, Kind, Proof, State, Ty};
use std::fmt::Write;

// Valid indices are nonnegative, so -1 can store the length of each array snapshot.
pub(super) const LENGTH: &str = "#xffffffffffffffff";

impl Proof<'_> {
    fn index(
        &mut self,
        state: &mut State,
        pos: usize,
        label: &'static str,
        index: &str,
        len: &str,
    ) {
        let next = self.goals.len();
        self.arithmetic(state, pos, label, &format!("(bvult {index} {len})"));
        if let Some(goal) = self.goals.get_mut(next) {
            goal.access = Some([index.into(), len.into()]);
        }
    }

    pub(super) fn literal(&mut self, text: &str) -> String {
        let data = self.fresh(Ty::Str);
        writeln!(
            self.script,
            "(assert (= (select {data} {LENGTH}) #x{:016x}))",
            text.len()
        )
        .unwrap();
        for (i, byte) in text.bytes().enumerate() {
            writeln!(
                self.script,
                "(assert (= (select {data} #x{i:016x}) #x{byte:016x}))"
            )
            .unwrap();
        }
        data
    }

    pub(super) fn builtin(
        &mut self,
        state: &mut State,
        op: Builtin,
        args: &[Expr],
        pos: usize,
    ) -> Result<String, Diagnostic> {
        match op {
            Builtin::TextLen | Builtin::TextByte => {
                let data = self.expr(state, &args[0])?;
                let len = self.bind(Ty::I64, format!("(select {data} {LENGTH})"));
                if op == Builtin::TextLen {
                    return Ok(len);
                }
                let index = self.expr(state, &args[1])?;
                self.index(state, pos, "text index out of bounds", &index, &len);
                Ok(self.bind(Ty::I64, format!("(text_byte {data} {index})")))
            }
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
                    self.index(state, pos, "vector index out of bounds", &arg, &len);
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
