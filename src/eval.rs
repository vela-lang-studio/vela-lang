use super::{Diagnostic, Program, ir::*};
use std::io::{Read, Write};

impl Program {
    pub fn run(&self, _input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        writeln!(output, "{}", eval(&self.body)?).map_err(|err| Diagnostic::new(0, err.to_string()))
    }
}

fn eval(expr: &Expr) -> Result<i64, Diagnostic> {
    use Op::*;
    match &expr.kind {
        Kind::Int(value) => Some(*value),
        Kind::Neg(inner) => eval(inner)?.checked_neg(),
        Kind::Binary(op, left, right) => {
            let a = eval(left)?;
            let b = eval(right)?;
            match op {
                Add => a.checked_add(b),
                Sub => a.checked_sub(b),
                Mul => a.checked_mul(b),
                Div | Rem if b == 0 => return Err(Diagnostic::new(expr.pos, "division by zero")),
                Div => a.checked_div(b),
                Rem => a.checked_rem(b),
            }
        }
    }
    .ok_or_else(|| Diagnostic::new(expr.pos, "integer overflow"))
}
