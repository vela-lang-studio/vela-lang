use super::{Diagnostic, Program, ir::*};
use std::io::{Read, Write};

impl Program {
    pub fn run(&self, _input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        let id = self.entry()?;
        let result = self.call(id, Vec::new(), 0)?;
        if self.functions[id].ret == Ty::I64 {
            writeln!(output, "{result}").map_err(|err| Diagnostic::new(0, err.to_string()))?;
        }
        Ok(())
    }

    fn call(&self, id: usize, args: Vec<i64>, depth: usize) -> Result<i64, Diagnostic> {
        let function = &self.functions[id];
        if depth >= 128 {
            return Err(Diagnostic::new(
                function.pos,
                "interpreter call depth exceeded",
            ));
        }
        let mut args = args;
        args.resize(function.locals.len(), 0);
        let mut frame = Frame {
            program: self,
            locals: args,
            depth,
        };
        Ok(frame.run_block(&function.body)?.expect("checked return"))
    }
}

struct Frame<'p> {
    program: &'p Program,
    locals: Vec<i64>,
    depth: usize,
}

impl Frame<'_> {
    fn run_block(&mut self, block: &Block) -> Result<Option<i64>, Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(id, value) | Stmt::Assign(id, value) => {
                    self.locals[*id] = self.eval(value)?
                }
                Stmt::While(cond, body) => {
                    while self.eval(cond)? != 0 {
                        if let Some(value) = self.run_block(body)? {
                            return Ok(Some(value));
                        }
                    }
                }
                Stmt::Eval(expr) => {
                    self.eval(expr)?;
                }
                Stmt::Return(value) => return self.eval(value).map(Some),
                Stmt::If(cond, yes, no) => {
                    let branch = if self.eval(cond)? != 0 { yes } else { no };
                    if let Some(value) = self.run_block(branch)? {
                        return Ok(Some(value));
                    }
                }
            }
        }
        Ok(None)
    }

    fn eval(&mut self, expr: &Expr) -> Result<i64, Diagnostic> {
        use Op::*;
        match &expr.kind {
            Kind::Unit => Some(0),
            Kind::Local(id) => Some(self.locals[*id]),
            Kind::Call(id, args) => {
                let values = args
                    .iter()
                    .map(|arg| self.eval(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                return self.program.call(*id, values, self.depth + 1);
            }
            Kind::Int(value) => Some(*value),
            Kind::Bool(value) => Some(i64::from(*value)),
            Kind::Not(inner) => Some(i64::from(self.eval(inner)? == 0)),
            Kind::Neg(inner) => self.eval(inner)?.checked_neg(),
            Kind::Binary(op, left, right) => {
                let a = self.eval(left)?;
                if (*op == And && a == 0) || (*op == Or && a != 0) {
                    return Ok(a);
                }
                let b = self.eval(right)?;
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
                    Div | Rem if b == 0 => {
                        return Err(Diagnostic::new(expr.pos, "division by zero"));
                    }
                    Div => a.checked_div(b),
                    Rem => a.checked_rem(b),
                }
            }
        }
        .ok_or_else(|| Diagnostic::new(expr.pos, "integer overflow"))
    }
}
