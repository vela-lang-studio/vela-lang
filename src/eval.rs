use super::{Diagnostic, Program, ir::*};
use std::io::{Read, Write};

impl Program {
    pub fn run(&self, _input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        writeln!(
            output,
            "{}",
            run_block(&self.body)?.expect("checked return")
        )
        .map_err(|err| Diagnostic::new(0, err.to_string()))
    }
}

fn run_block(block: &Block) -> Result<Option<i64>, Diagnostic> {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Return(value) => return eval(value).map(Some),
            Stmt::If(cond, yes, no) => {
                if let Some(value) = run_block(if eval(cond)? != 0 { yes } else { no })? {
                    return Ok(Some(value));
                }
            }
        }
    }
    Ok(None)
}

fn eval(expr: &Expr) -> Result<i64, Diagnostic> {
    use Op::*;
    match &expr.kind {
        Kind::Int(value) => Some(*value),
        Kind::Bool(value) => Some(i64::from(*value)),
        Kind::Not(inner) => Some(i64::from(eval(inner)? == 0)),
        Kind::Neg(inner) => eval(inner)?.checked_neg(),
        Kind::Binary(op, left, right) => {
            let a = eval(left)?;
            if (*op == And && a == 0) || (*op == Or && a != 0) {
                return Ok(a);
            }
            let b = eval(right)?;
            match op {
                And | Or => Some(b),
                Eq => Some(i64::from(a == b)),
                Ne => Some(i64::from(a != b)),
                Lt => Some(i64::from(a < b)),
                Le => Some(i64::from(a <= b)),
                Gt => Some(i64::from(a > b)),
                Ge => Some(i64::from(a >= b)),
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
