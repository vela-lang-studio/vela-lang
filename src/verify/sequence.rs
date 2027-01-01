use super::{Builtin, Diagnostic, Expr, Proof, State, Ty, calls};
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

    fn length(&mut self, data: &str) -> String {
        self.bind(Ty::I64, format!("(select {data} {LENGTH})"))
    }

    fn receiver(
        &mut self,
        state: &State,
        arg: &Expr,
    ) -> Result<(usize, String, String), Diagnostic> {
        let id = calls::borrow_slot(arg)?;
        let data = &state.locals[id];
        Ok((id, data.clone(), self.length(data)))
    }

    pub(super) fn builtin(
        &mut self,
        state: &mut State,
        op: Builtin,
        args: &[Expr],
        pos: usize,
    ) -> Result<String, Diagnostic> {
        use Builtin::*;
        match op {
            VecNew => {
                let data = self.fresh(Ty::Vector);
                Ok(self.bind(
                    Ty::Vector,
                    format!("(store {data} {LENGTH} #x0000000000000000)"),
                ))
            }
            VecLen | TextLen => {
                let data = self.expr(state, &args[0])?;
                Ok(self.length(&data))
            }
            VecGet | TextByte => {
                let data = self.expr(state, &args[0])?;
                let index = self.expr(state, &args[1])?;
                let len = self.length(&data);
                let (label, read) = if op == VecGet {
                    ("vector index out of bounds", "select")
                } else {
                    ("text index out of bounds", "text_byte")
                };
                self.index(state, pos, label, &index, &len);
                Ok(self.bind(Ty::I64, format!("({read} {data} {index})")))
            }
            VecSet => {
                let (id, data, len) = self.receiver(state, &args[0])?;
                let index = self.expr(state, &args[1])?;
                let value = self.expr(state, &args[2])?;
                self.index(state, pos, "vector index out of bounds", &index, &len);
                state.locals[id] = self.bind(Ty::Vector, format!("(store {data} {index} {value})"));
                Ok(String::new())
            }
            VecPush => {
                let (id, data, len) = self.receiver(state, &args[0])?;
                let value = self.expr(state, &args[1])?;
                self.arithmetic(
                    state,
                    pos,
                    "vector length overflow",
                    &format!("(bvult {len} #x7fffffffffffffff)"),
                );
                let next = self.bind(Ty::I64, format!("(bvadd {len} #x0000000000000001)"));
                state.locals[id] = self.bind(
                    Ty::Vector,
                    format!("(store (store {data} {len} {value}) {LENGTH} {next})"),
                );
                Ok(String::new())
            }
            VecPop => {
                let (id, data, len) = self.receiver(state, &args[0])?;
                self.arithmetic(
                    state,
                    pos,
                    "cannot pop an empty vector",
                    &format!("(bvsgt {len} #x0000000000000000)"),
                );
                let last = self.bind(Ty::I64, format!("(bvsub {len} #x0000000000000001)"));
                state.locals[id] = self.bind(Ty::Vector, format!("(store {data} {LENGTH} {last})"));
                Ok(self.bind(Ty::I64, format!("(select {data} {last})")))
            }
            _ => Err(Diagnostic::new(
                pos,
                "unsupported operation in verification",
            )),
        }
    }
}
