use super::{Builtin, Diagnostic, Expr, Proof, State, Ty, calls};
use std::fmt::Write;

// Valid indices are nonnegative, so -1 can store the length of each sequence.
pub(super) const LENGTH: &str = "#xffffffffffffffff";
const WORD: &str = "(_ BitVec 64)";

impl Proof<'_> {
    pub(super) fn declare_vector(&mut self, name: &str) {
        self.uses_sequences = true;
        writeln!(self.script, "(declare-fun {name} ({WORD}) {WORD})").unwrap();
        writeln!(
            self.script,
            "(assert (bvsge ({name} {LENGTH}) #x0000000000000000))"
        )
        .unwrap();
    }

    // A definition describes any read of this version, including an index
    // chosen by a caller after a function returns. No quantifier is required.
    pub(super) fn vector(&mut self, element: String) -> String {
        self.uses_sequences = true;
        let name = self.name();
        writeln!(
            self.script,
            "(define-fun {name} ((i {WORD})) {WORD} {element})"
        )
        .unwrap();
        name
    }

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

    pub(super) fn length(&mut self, data: &str, ty: Ty) -> String {
        let read = if ty == Ty::Str { "select " } else { "" };
        self.bind(Ty::I64, format!("({read}{data} {LENGTH})"))
    }

    fn receiver(
        &mut self,
        state: &State,
        arg: &Expr,
    ) -> Result<(usize, String, String), Diagnostic> {
        let id = calls::borrow_slot(arg)?;
        let data = &state.locals[id];
        Ok((id, data.clone(), self.length(data, arg.ty)))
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
            VecNew => Ok(self.vector("#x0000000000000000".into())),
            VecLen | TextLen => {
                let data = self.expr(state, &args[0])?;
                Ok(self.length(&data, args[0].ty))
            }
            VecGet | TextByte => {
                let data = self.expr(state, &args[0])?;
                let index = self.expr(state, &args[1])?;
                let len = self.length(&data, args[0].ty);
                let (label, read) = if op == VecGet {
                    ("vector index out of bounds", "")
                } else {
                    ("text index out of bounds", "text_byte ")
                };
                self.index(state, pos, label, &index, &len);
                Ok(self.bind(Ty::I64, format!("({read}{data} {index})")))
            }
            VecSet => {
                let (id, data, len) = self.receiver(state, &args[0])?;
                let index = self.expr(state, &args[1])?;
                let value = self.expr(state, &args[2])?;
                self.index(state, pos, "vector index out of bounds", &index, &len);
                self.check_write(state, id, pos, Some(&index));
                state.locals[id] = self.vector(format!("(ite (= i {index}) {value} ({data} i))"));
                Ok(String::new())
            }
            VecPush => {
                let (id, data, len) = self.receiver(state, &args[0])?;
                let value = self.expr(state, &args[1])?;
                self.check_write(state, id, pos, None);
                self.arithmetic(
                    state,
                    pos,
                    "vector length overflow",
                    &format!("(bvult {len} #x7fffffffffffffff)"),
                );
                let next = self.bind(Ty::I64, format!("(bvadd {len} #x0000000000000001)"));
                state.locals[id] = self.vector(format!(
                    "(ite (= i {LENGTH}) {next} (ite (= i {len}) {value} ({data} i)))"
                ));
                Ok(String::new())
            }
            VecPop => {
                let (id, data, len) = self.receiver(state, &args[0])?;
                self.check_write(state, id, pos, None);
                self.arithmetic(
                    state,
                    pos,
                    "cannot pop an empty vector",
                    &format!("(bvsgt {len} #x0000000000000000)"),
                );
                let last = self.bind(Ty::I64, format!("(bvsub {len} #x0000000000000001)"));
                state.locals[id] = self.vector(format!("(ite (= i {LENGTH}) {last} ({data} i))"));
                Ok(self.bind(Ty::I64, format!("({data} {last})")))
            }
            _ => Err(Diagnostic::new(
                pos,
                "unsupported operation in verification",
            )),
        }
    }
}
