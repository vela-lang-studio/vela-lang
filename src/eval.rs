use super::{Diagnostic, Program, ir::*};
use std::io::{Read, Write};

impl Program {
    pub fn run(&self, input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        let id = self.entry()?;
        let result = self.call(id, Vec::new(), 0, &mut Io { input, output })?;
        if self.functions[id].ret == Ty::I64 {
            writeln!(output, "{result}").map_err(|err| Diagnostic::new(0, err.to_string()))?;
        }
        Ok(())
    }

    fn call(
        &self,
        id: usize,
        args: Vec<i64>,
        depth: usize,
        io: &mut Io,
    ) -> Result<i64, Diagnostic> {
        let function = &self.functions[id];
        let mut args = args;
        args.resize(function.locals.len(), 0);
        let mut frame = Frame {
            program: self,
            io,
            locals: args,
            depth,
            result: 0,
        };
        for cond in &function.requires {
            frame.check(cond, "precondition")?;
        }
        frame.result = frame.run_block(&function.body)?.expect("checked return");
        for cond in &function.ensures {
            frame.check(cond, "postcondition")?;
        }
        Ok(frame.result)
    }
}

struct Io<'a> {
    input: &'a mut dyn Read,
    output: &'a mut dyn Write,
}

struct Frame<'p, 'a, 'io> {
    io: &'a mut Io<'io>,
    program: &'p Program,
    locals: Vec<i64>,
    depth: usize,
    result: i64,
}

impl Frame<'_, '_, '_> {
    fn check(&mut self, expr: &Expr, label: &str) -> Result<(), Diagnostic> {
        if self.eval(expr)? == 0 {
            return Err(Diagnostic::new(expr.pos, format!("{label} failed")));
        }
        Ok(())
    }

    fn run_block(&mut self, block: &Block) -> Result<Option<i64>, Diagnostic> {
        self.depth += 1;
        let value = self.statements(block);
        self.depth -= 1;
        value
    }

    fn statements(&mut self, block: &Block) -> Result<Option<i64>, Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(id, value) | Stmt::Assign(id, value) => {
                    self.locals[*id] = self.eval(value)?
                }
                Stmt::Assert(cond) => self.check(cond, "assertion")?,
                Stmt::While(cond, invariants, body) => loop {
                    for inv in invariants {
                        self.check(inv, "loop invariant")?;
                    }
                    if self.eval(cond)? == 0 {
                        break;
                    }
                    if let Some(value) = self.run_block(body)? {
                        return Ok(Some(value));
                    }
                },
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
        if self.depth >= 192 {
            return Err(Diagnostic::new(
                expr.pos,
                "interpreter stack limit exceeded",
            ));
        }
        self.depth += 1;
        let value = self.value(expr);
        self.depth -= 1;
        value
    }

    fn value(&mut self, expr: &Expr) -> Result<i64, Diagnostic> {
        use Op::*;
        match &expr.kind {
            Kind::Result => Some(self.result),
            Kind::Unit => Some(0),
            Kind::Local(id) => Some(self.locals[*id]),
            Kind::Call(id, args) => {
                let values = args
                    .iter()
                    .map(|arg| self.eval(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                return self.program.call(*id, values, self.depth + 1, self.io);
            }
            Kind::Builtin(builtin, args) => {
                let io_error = |e: std::io::Error| Diagnostic::new(expr.pos, e.to_string());
                match builtin {
                    Builtin::Read => {
                        let mut byte = [0u8];
                        return match self.io.input.read_exact(&mut byte) {
                            Ok(()) => Ok(i64::from(byte[0])),
                            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(-1),
                            Err(e) => Err(io_error(e)),
                        };
                    }
                    Builtin::Write => {
                        let byte = u8::try_from(self.eval(&args[0])?)
                            .map_err(|_| Diagnostic::new(expr.pos, "byte out of range"))?;
                        self.io.output.write_all(&[byte]).map_err(io_error)?;
                    }
                    Builtin::Println => {
                        let value = self.eval(&args[0])?;
                        writeln!(self.io.output, "{value}").map_err(io_error)?;
                    }
                }
                Some(0)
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
