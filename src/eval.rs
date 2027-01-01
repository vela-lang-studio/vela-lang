use super::{Diagnostic, Program, ir::*};
use std::io::{Read, Write};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone)]
enum Value {
    Number(i64),
    Record(Rc<[Value]>),
    Array(Rc<[Cell<i64>]>),
    Slice(Rc<[Cell<i64>]>, usize, usize),
    Vector(Rc<RefCell<Vec<i64>>>),
    Text(std::sync::Arc<str>),
}

impl Value {
    fn elements(&self) -> &[Cell<i64>] {
        match self {
            Self::Array(data) => data,
            Self::Slice(data, lo, hi) => &data[*lo..*hi],
            _ => unreachable!("type-checked array or slice"),
        }
    }

    fn project(&mut self, path: &[usize]) -> &mut Self {
        let mut place = self;
        for &index in path {
            let Self::Record(fields) = place else {
                unreachable!("expected a record")
            };
            place = &mut Rc::make_mut(fields)[index];
        }
        place
    }

    fn number(&self) -> i64 {
        let Self::Number(n) = self else {
            unreachable!("type-checked number")
        };
        *n
    }

    fn vector(&self) -> &RefCell<Vec<i64>> {
        let Self::Vector(vec) = self else {
            unreachable!("type-checked vector")
        };
        vec
    }

    fn text(&self) -> &[u8] {
        let Self::Text(text) = self else {
            unreachable!("type-checked string")
        };
        text.as_bytes()
    }
}

impl Program {
    pub fn run(&self, input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        if let Some(import) = self.first_c_import() {
            return Err(Diagnostic::new(
                import.pos,
                "interpreter cannot execute programs with C imports",
            ));
        }
        let id = self.entry()?;
        let result = self.call(id, Vec::new(), 0, &mut Io { input, output })?;
        if self.functions[id].ret == Ty::I64 {
            writeln!(output, "{}", result.number())
                .map_err(|err| Diagnostic::new(self.functions[id].pos, err.to_string()))?;
        }
        Ok(())
    }

    fn call(
        &self,
        id: usize,
        args: Vec<Value>,
        depth: usize,
        io: &mut Io,
    ) -> Result<Value, Diagnostic> {
        let function = &self.functions[id];
        let mut args = args;
        args.resize(function.locals.len(), Value::Number(0));
        let mut frame = Frame {
            program: self,
            io,
            locals: args,
            depth,
            result: Value::Number(0),
        };
        for cond in &function.requires {
            frame.check(cond, "precondition")?;
        }
        for (slot, expr) in function.entry_values() {
            frame.locals[slot] = frame.eval(expr)?;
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
    locals: Vec<Value>,
    depth: usize,
    result: Value,
}

impl Frame<'_, '_, '_> {
    fn check(&mut self, expr: &Expr, label: &str) -> Result<(), Diagnostic> {
        if self.eval(expr)?.number() == 0 {
            return Err(Diagnostic::new(expr.pos, format!("{label} failed")));
        }
        Ok(())
    }

    fn run_block(&mut self, block: &Block) -> Result<Option<Value>, Diagnostic> {
        self.depth += 1;
        let value = self.statements(block);
        for id in block.owned_vectors() {
            self.locals[id] = Value::Number(0);
        }
        self.depth -= 1;
        value
    }

    fn array_index(&mut self, index: &Expr, pos: usize, len: usize) -> Result<usize, Diagnostic> {
        let i = self.eval(index)?.number();
        if i as u64 >= len as u64 {
            return Err(Diagnostic::new(pos, "array index out of bounds"));
        }
        Ok(i as usize)
    }

    fn statements(&mut self, block: &Block) -> Result<Option<Value>, Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(id, value) | Stmt::Assign(id, value) => {
                    self.locals[*id] = self.eval(value)?
                }
                Stmt::Update(id, _, path, value) => {
                    let element = if let Some(e) = &path.element {
                        let len = match e.container {
                            Ty::Slice(_) => self.locals[*id].elements().len(),
                            ty => ty.array().count as usize,
                        };
                        Some(self.array_index(&e.index, e.pos, len)?)
                    } else {
                        None
                    };
                    let new = self.eval(value)?;
                    let place = self.locals[*id].project(&path.indices);
                    if let Some(i) = element {
                        if let Value::Array(data) = place {
                            Rc::make_mut(data)[i].set(new.number());
                        } else {
                            place.elements()[i].set(new.number());
                        }
                    } else {
                        *place = new;
                    }
                }
                Stmt::Assert(cond) => self.check(cond, "assertion")?,
                Stmt::While(cond, invariants, body) => loop {
                    for inv in invariants {
                        self.check(inv, "loop invariant")?;
                    }
                    if self.eval(cond)?.number() == 0 {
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
                    let branch = if self.eval(cond)?.number() != 0 {
                        yes
                    } else {
                        no
                    };
                    if let Some(value) = self.run_block(branch)? {
                        return Ok(Some(value));
                    }
                }
            }
        }
        Ok(None)
    }

    fn eval(&mut self, expr: &Expr) -> Result<Value, Diagnostic> {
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

    fn value(&mut self, expr: &Expr) -> Result<Value, Diagnostic> {
        use Op::*;
        match &expr.kind {
            Kind::Array(values) => {
                let mut result = values
                    .iter()
                    .map(|v| self.eval(v).map(|n| Cell::new(n.number())))
                    .collect::<Result<Vec<_>, _>>()?;
                result.resize(expr.ty.array().count as usize, result[0].clone());
                return Ok(Value::Array(result.into()));
            }
            Kind::View(view) => {
                let len = if let Ty::Array(a) = view.base.ty {
                    a.count as usize
                } else {
                    self.locals[view.base.owner().expect("slice parameter")]
                        .elements()
                        .len()
                };
                let begin = if let Some(lo) = &view.start {
                    self.eval(lo)?.number() as u64
                } else {
                    0
                };
                let end = if let Some(hi) = &view.end {
                    self.eval(hi)?.number() as u64
                } else {
                    len as u64
                };
                if begin > end || end > len as u64 {
                    return Err(Diagnostic::new(expr.pos, "slice out of bounds"));
                }
                // Detach the owner's value once. Reborrows of a slice share the detached cells.
                let base = if expr.ty.is_exclusive() && matches!(view.base.ty, Ty::Array(_)) {
                    let (id, _, path) = view.place();
                    let place = self.locals[id].project(&path);
                    let Value::Array(data) = place else {
                        unreachable!("expected an array")
                    };
                    Rc::make_mut(data);
                    place.clone()
                } else {
                    self.eval(&view.base)?
                };
                let (data, offset) = match base {
                    Value::Array(data) => (data, 0),
                    Value::Slice(data, lo, _) => (data, lo),
                    _ => unreachable!("type-checked array or slice"),
                };
                return Ok(Value::Slice(
                    data,
                    offset + begin as usize,
                    offset + end as usize,
                ));
            }
            Kind::Length(base) => {
                return Ok(Value::Number(self.eval(base)?.elements().len() as i64));
            }
            Kind::Index(base, index) => {
                let value = self.eval(base)?;
                let items = value.elements();
                let i = self.array_index(index, expr.pos, items.len())?;
                return Ok(Value::Number(items[i].get()));
            }
            Kind::Record(fields) => {
                let mut values = vec![Value::Number(0); fields.len()];
                for (index, field) in fields {
                    values[*index] = self.eval(field)?;
                }
                return Ok(Value::Record(values.into()));
            }
            Kind::Field(base, field) => {
                let Value::Record(fields) = self.eval(base)? else {
                    unreachable!("type-checked record")
                };
                return Ok(fields[*field].clone());
            }
            Kind::Result => return Ok(self.result.clone()),
            Kind::Str(s) => return Ok(Value::Text(s.clone())),
            Kind::Unit => Some(0),
            Kind::Local(id) if expr.ty == Ty::Vector => {
                return Ok(std::mem::replace(&mut self.locals[*id], Value::Number(0)));
            }
            Kind::Local(id) | Kind::Borrow(id) => return Ok(self.locals[*id].clone()),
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
                    Builtin::VecNew => return Ok(Value::Vector(Rc::default())),
                    Builtin::VecLen => {
                        let vec = self.eval(&args[0])?;
                        return Ok(Value::Number(vec.vector().borrow().len() as i64));
                    }
                    Builtin::VecPop => {
                        let vec = self.eval(&args[0])?;
                        let item = vec.vector().borrow_mut().pop().ok_or_else(|| {
                            Diagnostic::new(expr.pos, "cannot pop an empty vector")
                        })?;
                        return Ok(Value::Number(item));
                    }
                    Builtin::VecPush => {
                        let vec = self.eval(&args[0])?;
                        let item = self.eval(&args[1])?.number();
                        vec.vector().borrow_mut().push(item);
                    }
                    Builtin::VecGet | Builtin::VecSet => {
                        let vec = self.eval(&args[0])?;
                        let index = self.eval(&args[1])?.number();
                        let bounds = || Diagnostic::new(expr.pos, "vector index out of bounds");
                        if *builtin == Builtin::VecGet {
                            return Ok(Value::Number(
                                *vec.vector()
                                    .borrow()
                                    .get(usize::try_from(index).map_err(|_| bounds())?)
                                    .ok_or_else(bounds)?,
                            ));
                        }
                        let item = self.eval(&args[2])?.number();
                        *vec.vector()
                            .borrow_mut()
                            .get_mut(usize::try_from(index).map_err(|_| bounds())?)
                            .ok_or_else(bounds)? = item;
                    }
                    Builtin::Print | Builtin::Println => {
                        let value = self.eval(&args[0])?;
                        if args[0].ty == Ty::Str {
                            self.io.output.write_all(value.text()).map_err(io_error)?;
                        } else {
                            write!(self.io.output, "{}", value.number()).map_err(io_error)?;
                        }
                        if *builtin == Builtin::Println {
                            self.io.output.write_all(b"\n").map_err(io_error)?;
                        }
                    }
                    Builtin::TextLen => {
                        return Ok(Value::Number(self.eval(&args[0])?.text().len() as i64));
                    }
                    Builtin::TextByte => {
                        let text = self.eval(&args[0])?;
                        let index = self.eval(&args[1])?.number();
                        let byte = text
                            .text()
                            .get(usize::try_from(index).unwrap_or(usize::MAX))
                            .ok_or_else(|| Diagnostic::new(expr.pos, "text index out of bounds"))?;
                        return Ok(Value::Number(i64::from(*byte)));
                    }
                    Builtin::Read => {
                        self.io
                            .output
                            .flush()
                            .map_err(|err| Diagnostic::new(expr.pos, err.to_string()))?;
                        let mut byte = [0u8];
                        return match self.io.input.read_exact(&mut byte) {
                            Ok(()) => Ok(Value::Number(i64::from(byte[0]))),
                            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                                Ok(Value::Number(-1))
                            }
                            Err(e) => Err(io_error(e)),
                        };
                    }
                    Builtin::Write => {
                        let byte = u8::try_from(self.eval(&args[0])?.number())
                            .map_err(|_| Diagnostic::new(expr.pos, "byte out of range"))?;
                        self.io.output.write_all(&[byte]).map_err(io_error)?;
                    }
                }
                Some(0)
            }
            Kind::Cast(inner) => {
                let n = self.eval(inner)?.number();
                (n >= 0 || !expr.ty.needs_sign_check(inner.ty)).then_some(n)
            }
            Kind::Int(value) => Some(*value),
            Kind::Bool(value) => Some(i64::from(*value)),
            Kind::Not(inner) => Some(i64::from(self.eval(inner)?.number() == 0)),
            Kind::Neg(inner) if expr.ty == Ty::U64 => {
                (self.eval(inner)?.number() == 0).then_some(0)
            }
            Kind::Neg(inner) => self.eval(inner)?.number().checked_neg(),
            Kind::Binary(op, left, right) => {
                let a = self.eval(left)?.number();
                if (*op == And && a == 0) || (*op == Or && a != 0) {
                    return Ok(Value::Number(a));
                }
                let b = self.eval(right)?.number();
                let unsigned = left.ty == Ty::U64;
                let (u, v) = (a as u64, b as u64);
                let order = if unsigned { u.cmp(&v) } else { a.cmp(&b) };
                match op {
                    And | Or => Some(b),
                    BitAnd => Some(a & b),
                    BitOr => Some(a | b),
                    BitXor => Some(a ^ b),
                    Shl | Shr if (b as u64) >= u64::from(left.ty.bits()) => {
                        return Err(Diagnostic::new(expr.pos, "shift count out of range"));
                    }
                    Shl => {
                        let padding = 64 - left.ty.bits();
                        let bits = (a << b) << padding;
                        Some(if left.ty.signed() {
                            bits >> padding
                        } else {
                            ((bits as u64) >> padding) as i64
                        })
                    }
                    Shr if unsigned => Some((u >> b) as i64),
                    Shr => Some(a >> b),
                    Eq => Some(i64::from(a == b)),
                    Ne => Some(i64::from(a != b)),
                    Lt => Some(i64::from(order.is_lt())),
                    Le => Some(i64::from(order.is_le())),
                    Gt => Some(i64::from(order.is_gt())),
                    Ge => Some(i64::from(order.is_ge())),
                    Add if unsigned => u.checked_add(v).map(|n| n as i64),
                    Sub if unsigned => u.checked_sub(v).map(|n| n as i64),
                    Mul if unsigned => u.checked_mul(v).map(|n| n as i64),
                    Add => a.checked_add(b),
                    Sub => a.checked_sub(b),
                    Mul => a.checked_mul(b),
                    Div | Rem if b == 0 => {
                        return Err(Diagnostic::new(expr.pos, "division by zero"));
                    }
                    Div if unsigned => Some((u / v) as i64),
                    Rem if unsigned => Some((u % v) as i64),
                    Div | Rem if b == -1 && i128::from(a) == left.ty.min() => None,
                    Div => a.checked_div(b),
                    Rem => a.checked_rem(b),
                }
            }
        }
        .filter(|&n| {
            !expr.ty.is_integer()
                || expr.ty.bits() == 64
                || (expr.ty.min()..=expr.ty.max()).contains(&i128::from(n))
        })
        .map(Value::Number)
        .ok_or_else(|| Diagnostic::new(expr.pos, "integer overflow"))
    }
}
