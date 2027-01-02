mod builtins;
mod locals;
mod module;
mod records;
mod slices;
mod vector;

use crate::{Diagnostic, ir::*};
use wasm_encoder::{
    self as wasm,
    BlockType::Empty,
    Encode, Instruction as I, ValType,
    ValType::{I32, I64},
};

struct Body<'a> {
    errors: &'a mut Vec<&'static str>,
    strings: &'a mut Option<Vec<u8>>,
    code: Vec<u8>,
    locals: locals::Locals,
    records: &'a [Record],
    ids: &'a module::TypeIds,
    temp: u32,
    result_temp: u32,
    vector_temp: u32,
    first_function: u32,
    write_id: u32,
    write_err_id: u32,
    decimal_id: u32,
}

impl Body<'_> {
    fn generate(&mut self, f: &Function, result: Option<ValType>) -> Result<(), Diagnostic> {
        for (index, param) in f.locals[..f.params].iter().enumerate() {
            if param.ty == Ty::Bool {
                self.seq(&[I::LocalGet(index as u32), I::I32Const(1), I::I32GtU]);
                self.trap_if(f.pos, "invalid boolean");
            } else if param.ty.is_integer() && param.ty.bits() < 64 {
                self.emit(I::LocalGet(index as u32));
                self.check_width(param.ty, f.pos);
                self.emit(I::Drop);
            }
        }
        for condition in &f.requires {
            self.check(condition, "precondition failed")?;
        }
        for (slot, expr) in f.entry_values() {
            self.expr(expr)?;
            self.emit(I::LocalSet(slot as u32));
        }
        // Every return branches to a single epilogue, including returns from a loop.
        self.emit(I::Block(result.map_or(Empty, wasm::BlockType::Result)));
        self.block(&f.body, 0)?;
        self.seq(&[I::Unreachable, I::End]);
        if result.is_some() && !f.ensures.is_empty() {
            self.emit(I::LocalTee(self.result_temp));
        }
        for condition in &f.ensures {
            self.check(condition, "postcondition failed")?;
        }
        self.emit(I::End);
        Ok(())
    }

    fn emit(&mut self, instruction: I) {
        instruction.encode(&mut self.code);
    }

    fn seq(&mut self, ops: &[I]) {
        for op in ops {
            op.encode(&mut self.code);
        }
    }

    fn trap_if(&mut self, pos: usize, message: &'static str) {
        let id = self
            .errors
            .iter()
            .position(|&s| s == message)
            .unwrap_or_else(|| {
                self.errors.push(message);
                self.errors.len() - 1
            });
        let tag = ((pos as i64) << 8) | (id as i64 + 1);
        self.seq(&[
            I::If(Empty),
            I::I64Const(tag),
            I::GlobalSet(0),
            I::Unreachable,
            I::End,
        ]);
    }

    fn extend(&mut self, ty: Ty) {
        use I::*;
        match ty {
            Ty::I8 => self.emit(I64Extend8S),
            Ty::I16 => self.emit(I64Extend16S),
            Ty::I32 => self.emit(I64Extend32S),
            Ty::U8 | Ty::U16 | Ty::U32 => self.seq(&[I64Const(ty.max() as i64), I64And]),
            Ty::I64 | Ty::U64 => {}
            _ => unreachable!("expected integer type"),
        }
    }

    fn check_width(&mut self, ty: Ty, pos: usize) {
        use I::*;
        if ty.bits() < 64 {
            self.emit(LocalTee(self.temp));
            self.extend(ty);
            self.seq(&[LocalGet(self.temp), I64Ne]);
            self.trap_if(pos, "integer overflow");
            self.emit(LocalGet(self.temp));
        }
    }

    fn check_division_overflow(&mut self, dividend: u32, divisor: u32, ty: Ty, pos: usize) {
        use I::*;
        self.seq(&[LocalGet(dividend), I64Const(ty.min() as i64), I64Eq]);
        self.seq(&[LocalGet(divisor), I64Const(-1), I64Eq, I32And]);
        self.trap_if(pos, "integer overflow");
    }

    fn arithmetic(&mut self, op: Op, ty: Ty, pos: usize) {
        use I::*;
        if ty.bits() < 64 && matches!(op, Op::Add | Op::Sub | Op::Mul) {
            // Even u32::MAX squared fits the unsigned 64-bit lane.
            self.emit(match op {
                Op::Add => I64Add,
                Op::Sub => I64Sub,
                _ => I64Mul,
            });
            self.check_width(ty, pos);
            return;
        }
        let (a, b, result) = (self.temp, self.temp + 1, self.temp + 2);
        self.seq(&[LocalSet(b), LocalSet(a)]);
        match op {
            Op::Add | Op::Sub => {
                let add = op == Op::Add;
                self.seq(&[
                    LocalGet(a),
                    LocalGet(b),
                    if add { I64Add } else { I64Sub },
                    LocalSet(result),
                ]);
                if ty.signed() {
                    // Addition overflows when both input signs differ from the result.
                    // Subtraction needs opposite input signs and a sign change from a.
                    self.seq(&[LocalGet(a), LocalGet(if add { result } else { b }), I64Xor]);
                    self.seq(&[LocalGet(if add { b } else { a }), LocalGet(result), I64Xor]);
                    self.seq(&[I64And, I64Const(0), I64LtS]);
                } else if add {
                    self.seq(&[LocalGet(result), LocalGet(a), I64LtU]);
                } else {
                    self.seq(&[LocalGet(a), LocalGet(b), I64LtU]);
                }
                self.trap_if(pos, "integer overflow");
                self.emit(LocalGet(result));
            }
            Op::Mul => {
                self.seq(&[LocalGet(a), LocalGet(b), I64Mul, LocalSet(result)]);
                self.seq(&[LocalGet(b), I64Const(0), I64Ne, If(Empty)]);
                // Divide the wrapped product back, guarding MIN / -1 before the hardware trap.
                if ty.signed() {
                    self.check_division_overflow(result, b, ty, pos);
                }
                let div = if ty.signed() { I64DivS } else { I64DivU };
                self.seq(&[LocalGet(result), LocalGet(b), div, LocalGet(a), I64Ne]);
                self.trap_if(pos, "integer overflow");
                self.seq(&[End, LocalGet(result)]);
            }
            Op::Div | Op::Rem => {
                self.seq(&[LocalGet(b), I64Eqz]);
                self.trap_if(pos, "division by zero");
                if ty.signed() {
                    self.check_division_overflow(a, b, ty, pos);
                }
                let instruction = match (op == Op::Div, ty.signed()) {
                    (true, true) => I64DivS,
                    (true, false) => I64DivU,
                    (false, true) => I64RemS,
                    (false, false) => I64RemU,
                };
                self.seq(&[LocalGet(a), LocalGet(b), instruction]);
            }
            Op::Shl | Op::Shr => {
                self.seq(&[LocalGet(b), I64Const(i64::from(ty.bits())), I64GeU]);
                self.trap_if(pos, "shift count out of range");
                let shift = match op {
                    Op::Shl => I64Shl,
                    _ if ty.signed() => I64ShrS,
                    _ => I64ShrU,
                };
                self.seq(&[LocalGet(a), LocalGet(b), shift]);
                if op == Op::Shl {
                    self.extend(ty);
                }
            }
            _ => unreachable!("expected an arithmetic operation"),
        }
    }

    fn check(&mut self, condition: &Expr, message: &'static str) -> Result<(), Diagnostic> {
        self.expr(condition)?;
        self.emit(I::I32Eqz);
        self.trap_if(condition.pos, message);
        Ok(())
    }

    fn block(&mut self, block: &Block, depth: u32) -> Result<(), Diagnostic> {
        for stmt in &block.stmts {
            let mark = self.locals.mark();
            match stmt {
                Stmt::Return(value) => {
                    self.expr(value)?;
                    self.emit(I::Br(depth));
                }
                Stmt::Let(id, value) | Stmt::Assign(id, value) => {
                    self.expr(value)?;
                    self.emit(I::LocalSet(*id as u32));
                }
                Stmt::Update(id, ty, path, value) => {
                    self.emit(I::LocalGet(*id as u32));
                    if matches!(ty, Ty::Slice(_)) {
                        let e = path.element.as_ref().expect("slice store");
                        self.slice_index(*ty, &e.index, e.pos)?;
                        self.expr(value)?;
                        self.emit(I::ArraySet(vector::BUFFER));
                    } else {
                        self.update(*ty, &path.indices, path.element.as_deref(), value)?;
                        self.emit(I::LocalSet(*id as u32));
                    }
                }
                Stmt::Eval(value) => self.expr(value)?,
                Stmt::If(cond, yes, no) => {
                    self.expr(cond)?;
                    self.emit(I::If(Empty));
                    self.block(yes, depth + 1)?;
                    self.emit(I::Else);
                    self.block(no, depth + 1)?;
                    self.emit(I::End);
                }
                Stmt::While(cond, invariants, body) => {
                    self.emit(I::Loop(Empty));
                    for invariant in invariants {
                        self.check(invariant, "loop invariant failed")?;
                    }
                    self.expr(cond)?;
                    self.emit(I::If(Empty));
                    self.block(body, depth + 2)?;
                    self.emit(I::Br(1));
                    self.emit(I::End);
                    self.emit(I::End);
                }
                Stmt::Assert(value) => self.check(value, "assertion failed")?,
            }
            self.locals.release(mark);
        }
        if !block.returns {
            for id in block.owned_vectors() {
                self.clear_vector(id as u32);
            }
        }
        Ok(())
    }

    fn array_index(&mut self, index: &Expr, pos: usize, a: Array) -> Result<(), Diagnostic> {
        self.expr(index)?;
        self.seq(&[
            I::LocalTee(self.temp),
            I::I64Const(i64::from(a.count)),
            I::I64GeU,
        ]);
        self.trap_if(pos, "array index out of bounds");
        self.seq(&[I::LocalGet(self.temp), I::I32WrapI64]);
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        // Only the operand stack carries the result out of the expression.
        let mark = self.locals.mark();
        self.emit_expr(expr)?;
        self.locals.release(mark);
        Ok(())
    }

    fn emit_expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            Kind::Array(elements) => {
                for e in elements {
                    self.expr(e)?;
                }
                let count = expr.ty.array().count;
                if elements.len() == 1 {
                    self.seq(&[I::I32Const(count as i32), I::ArrayNew(vector::BUFFER)]);
                } else {
                    self.emit(I::ArrayNewFixed {
                        array_type_index: vector::BUFFER,
                        array_size: count,
                    });
                }
            }
            Kind::View(view) => self.view(view, expr.ty.is_exclusive(), expr.pos)?,
            Kind::Length(base) => {
                self.expr(base)?;
                if matches!(base.ty, Ty::Slice(_)) {
                    self.slice_field(2);
                } else {
                    self.emit(I::ArrayLen);
                }
                self.emit(I::I64ExtendI32U);
            }
            Kind::Index(base, index) => {
                self.expr(base)?;
                if matches!(base.ty, Ty::Slice(_)) {
                    self.slice_index(base.ty, index, expr.pos)?;
                } else {
                    self.array_index(index, expr.pos, base.ty.array())?;
                }
                self.emit(I::ArrayGet(vector::BUFFER));
            }
            Kind::Record(fields) => self.construct(expr.ty, fields)?,
            Kind::Field(base, index) => {
                self.expr(base)?;
                self.get_field(base.ty, *index);
            }
            Kind::Str(text) => {
                let bytes = self.strings.get_or_insert_default();
                let offset = bytes.len();
                if offset.saturating_add(text.len()) > u32::MAX as usize {
                    return Err(Diagnostic::new(expr.pos, "Wasm text exceeds address space"));
                }
                bytes.extend_from_slice(text.as_bytes());
                self.emit(I::I64Const(((text.len() as i64) << 32) | offset as i64));
            }
            Kind::Builtin(builtin, args) => {
                for arg in args {
                    self.expr(arg)?;
                }
                self.builtin(*builtin, args, expr.pos);
            }
            Kind::Cast(inner) => {
                self.expr(inner)?;
                if expr.ty.needs_sign_check(inner.ty) {
                    self.seq(&[I::LocalTee(self.temp), I::I64Const(0), I::I64LtS]);
                    self.trap_if(expr.pos, "integer overflow");
                    self.emit(I::LocalGet(self.temp));
                }
                self.check_width(expr.ty, expr.pos);
            }
            Kind::Int(n) => self.emit(I::I64Const(*n)),
            Kind::Bool(b) => self.emit(I::I32Const(i32::from(*b))),
            Kind::Unit => {}
            Kind::Result => self.emit(I::LocalGet(self.result_temp)),
            Kind::Local(id) | Kind::Borrow(id) => {
                self.emit(I::LocalGet(*id as u32));
                if expr.ty.is_owner() {
                    self.clear_vector(*id as u32);
                }
            }
            Kind::Call(id, args) => {
                for arg in args {
                    self.expr(arg)?;
                }
                self.emit(I::Call(self.first_function + *id as u32));
            }
            Kind::Not(value) => {
                self.expr(value)?;
                self.emit(I::I32Eqz);
            }
            Kind::Neg(value) => {
                self.emit(I::I64Const(0));
                self.expr(value)?;
                self.arithmetic(Op::Sub, expr.ty, expr.pos);
            }
            Kind::Binary(op @ (Op::And | Op::Or), a, b) => {
                self.expr(a)?;
                if *op == Op::Or {
                    self.emit(I::I32Eqz);
                }
                self.emit(I::If(wasm::BlockType::Result(I32)));
                self.expr(b)?;
                self.seq(&[I::Else, I::I32Const(i32::from(*op == Op::Or)), I::End]);
            }
            Kind::Binary(op, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
                self.emit(match op {
                    Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem | Op::Shl | Op::Shr => {
                        self.arithmetic(*op, a.ty, expr.pos);
                        return Ok(());
                    }
                    Op::Eq if a.ty == Ty::Bool => I::I32Eq,
                    Op::BitAnd => I::I64And,
                    Op::BitOr => I::I64Or,
                    Op::BitXor => I::I64Xor,
                    Op::Ne if a.ty == Ty::Bool => I::I32Ne,
                    Op::Eq => I::I64Eq,
                    Op::Ne => I::I64Ne,
                    Op::Lt if !a.ty.signed() => I::I64LtU,
                    Op::Gt if !a.ty.signed() => I::I64GtU,
                    Op::Le if !a.ty.signed() => I::I64LeU,
                    Op::Ge if !a.ty.signed() => I::I64GeU,
                    Op::Lt => I::I64LtS,
                    Op::Gt => I::I64GtS,
                    Op::Le => I::I64LeS,
                    Op::Ge => I::I64GeS,
                    Op::And | Op::Or => unreachable!("short circuit"),
                });
            }
        }
        Ok(())
    }
}
