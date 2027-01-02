use super::{Call, narrow};
use crate::{Diagnostic, ir::*};

const ARGUMENTS: [u8; 6] = [7, 6, 2, 1, 8, 9];

pub(super) fn encode(f: &Function, call: Option<Call<'_>>) -> Result<Vec<u8>, Diagnostic> {
    let mut emitter = Emitter {
        bytes: vec![],
        stack: vec![],
        params: f.params,
    };
    emitter.predicates(&f.requires)?;
    let target = if let Some(call) = call {
        emitter.prefix(call.prefix)?;
        let resume = emitter.call(call.args)?;
        if let Some((slot, rest)) = call.binding {
            emitter.bytes.extend([0x49, 0x89, 0xc2]); // mov r10, rax
            emitter.extend(call.helper.ret);
            emitter.bind(slot, rest, false)?;
        }
        for _ in emitter.stack.drain(..) {
            emitter.bytes.extend([0x41, 0x5b]); // pop r11 (local or padding)
        }
        Some((call.helper, resume))
    } else {
        emitter.block(&f.body.stmts, false)?;
        None
    };
    if !f.ensures.is_empty() {
        emitter.bytes.extend([0x49, 0x89, 0xc2]); // mov r10, rax
        emitter.predicates(&f.ensures)?;
        emitter.bytes.extend([0x4c, 0x89, 0xd0]); // mov rax, r10
    }
    emitter.bytes.push(0xc3);
    if let Some((helper, resume)) = target {
        patch(&mut emitter.bytes, resume)?;
        emitter.bytes.extend(encode(helper, None)?);
    }
    Ok(emitter.bytes)
}

struct Emitter {
    bytes: Vec<u8>,
    // A saved operand takes the same space as a bound variable.
    stack: Vec<Option<usize>>,
    params: usize,
}

fn patch(bytes: &mut [u8], next: usize) -> Result<(), Diagnostic> {
    let displacement = i32::try_from(bytes.len() - next)
        .map_err(|_| Diagnostic::tool("certified branch too large"))?;
    bytes[next - 4..next].copy_from_slice(&displacement.to_le_bytes());
    Ok(())
}

impl Emitter {
    fn slot_offset(&self, id: usize, pos: usize) -> Result<[u8; 4], Diagnostic> {
        let index = self
            .stack
            .iter()
            .rev()
            .position(|slot| *slot == Some(id))
            .ok_or_else(|| Diagnostic::new(pos, "missing certified binding"))?;
        i32::try_from(8 * index)
            .map(i32::to_le_bytes)
            .map_err(|_| Diagnostic::new(pos, "certified stack offset too large"))
    }

    fn assign(&mut self, id: usize, value: &Expr) -> Result<(), Diagnostic> {
        self.expr(value)?;
        let offset = self.slot_offset(id, value.pos)?;
        self.bytes.extend([0x48, 0x89, 0x84, 0x24]); // mov [rsp+disp32], rax
        self.bytes.extend(offset);
        Ok(())
    }

    fn push(&mut self, slot: Option<usize>) {
        self.bytes.push(0x50);
        self.stack.push(slot);
    }

    fn prefix(&mut self, stmts: &[Stmt]) -> Result<(), Diagnostic> {
        let locals = stmts.iter().filter(|s| matches!(s, Stmt::Let(..))).count();
        if locals % 2 == 1 {
            self.push(None); // pad below the locals to preserve call alignment
        }
        for stmt in stmts {
            match stmt {
                Stmt::Let(id, value) => {
                    self.expr(value)?;
                    self.push(Some(*id));
                }
                Stmt::Assign(id, value) => self.assign(*id, value)?,
                Stmt::Assert(test) => self.predicates(std::slice::from_ref(test))?,
                _ => return Err(Diagnostic::tool("unsupported certified call prefix")),
            }
        }
        Ok(())
    }

    fn bind(&mut self, id: usize, rest: &[Stmt], tagged: bool) -> Result<(), Diagnostic> {
        self.push(Some(id));
        self.block(rest, tagged)?;
        self.stack.pop();
        if tagged {
            self.bytes.extend([0x48, 0x8d, 0x64, 0x24, 8]); // lea rsp,[rsp+8]
        } else {
            self.bytes.extend([0x41, 0x5b]); // pop r11
        }
        Ok(())
    }

    // A block with a shared successor sets R11 to 1 on return or 0 on fallthrough.
    fn block(&mut self, body: &[Stmt], tagged: bool) -> Result<(), Diagnostic> {
        match body {
            [] => {
                if !tagged {
                    return Err(Diagnostic::tool("missing certified return"));
                }
                self.bytes.extend([0x41, 0xbb, 0, 0, 0, 0]); // mov r11d, 0
            }
            [Stmt::Return(v)] => {
                self.expr(v)?;
                if tagged {
                    self.bytes.extend([0x41, 0xbb, 1, 0, 0, 0]); // mov r11d, 1
                }
            }
            [Stmt::Let(id, value), rest @ ..] => {
                self.expr(value)?;
                self.bind(*id, rest, tagged)?;
            }
            [Stmt::Assign(id, value), rest @ ..] => {
                self.assign(*id, value)?;
                self.block(rest, tagged)?;
            }
            [Stmt::While(test, invariants, body), rest @ ..] => {
                let header = self.bytes.len();
                self.predicates(invariants)?;
                self.expr(test)?;
                self.bytes
                    .extend([0x48, 0x85, 0xc0, 0x0f, 0x84, 0, 0, 0, 0]);
                let next = self.bytes.len();
                self.updates(&body.stmts, test.pos)?;
                let distance = i32::try_from(self.bytes.len() + 5 - header)
                    .map_err(|_| Diagnostic::new(test.pos, "certified loop too large"))?;
                self.bytes.push(0xe9);
                self.bytes.extend((-distance).to_le_bytes());
                patch(&mut self.bytes, next)?;
                self.block(rest, tagged)?;
            }
            [Stmt::Assert(c), rest @ ..] => self.select(
                c,
                |out| out.block(rest, tagged),
                |out| {
                    out.bytes.extend([0x0f, 0x0b]);
                    Ok(())
                },
            )?,
            [Stmt::If(c, yes, no), rest @ ..] if yes.returns && no.stmts.is_empty() => self
                .select(
                    c,
                    |out| out.block(&yes.stmts, tagged),
                    |out| out.block(rest, tagged),
                )?,
            [Stmt::If(c, yes, no), rest @ ..] => {
                let signal = tagged || !rest.is_empty();
                self.select(
                    c,
                    |out| out.block(&yes.stmts, signal),
                    |out| out.block(&no.stmts, signal),
                )?;
                if !rest.is_empty() {
                    self.bytes
                        .extend([0x4d, 0x85, 0xdb, 0x0f, 0x85, 0, 0, 0, 0]); // test r11,r11; jnz end
                    let next = self.bytes.len();
                    self.block(rest, tagged)?;
                    patch(&mut self.bytes, next)?;
                }
            }
            _ => return Err(Diagnostic::tool("unsupported certified function body")),
        }
        Ok(())
    }

    fn updates(&mut self, body: &[Stmt], pos: usize) -> Result<(), Diagnostic> {
        for stmt in body {
            match stmt {
                Stmt::Assign(id, value) => self.assign(*id, value)?,
                Stmt::If(test, yes, no) => self.select(
                    test,
                    |out| out.updates(&yes.stmts, test.pos),
                    |out| out.updates(&no.stmts, test.pos),
                )?,
                _ => return Err(Diagnostic::new(pos, "unsupported certified loop body")),
            }
        }
        Ok(())
    }

    fn predicates(&mut self, list: &[Expr]) -> Result<(), Diagnostic> {
        for e in list {
            self.expr(e)?;
            self.bytes
                .extend([0x48, 0x85, 0xc0, 0x75, 0x02, 0x0f, 0x0b]); // test rax, rax; jnz +2; ud2
        }
        Ok(())
    }

    fn load_argument(&mut self, reg: u8) {
        self.bytes.extend([
            if reg >= 8 { 0x4c } else { 0x48 },
            0x89,
            0xc0 | (reg & 7) << 3,
        ]);
    }

    fn pop_arguments(&mut self, count: usize) {
        for &reg in ARGUMENTS[..count].iter().rev() {
            if reg >= 8 {
                self.bytes.push(0x41);
            }
            self.bytes.push(0x58 | (reg & 7));
        }
    }

    fn call(&mut self, args: &[Expr]) -> Result<usize, Diagnostic> {
        // One alignment word and all six incoming registers survive the call.
        let depth = self.stack.len();
        self.push(None);
        for reg in ARGUMENTS {
            self.load_argument(reg);
            self.push(None);
        }
        // Finish every expression before overwriting any argument register.
        for arg in args {
            self.expr(arg)?;
            self.push(None);
        }
        self.pop_arguments(args.len());
        self.bytes.extend([0xe8, 0, 0, 0, 0]);
        let resume = self.bytes.len();
        self.pop_arguments(ARGUMENTS.len());
        self.bytes.extend([0x41, 0x5b]); // pop r11 (discard alignment word)
        self.stack.truncate(depth);
        Ok(resume)
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            Kind::Local(id) if *id >= self.params => {
                let offset = self.slot_offset(*id, expr.pos)?;
                self.bytes.extend([0x48, 0x8b, 0x84, 0x24]); // mov rax,[rsp+disp32]
                self.bytes.extend(offset);
            }
            Kind::Local(id) => {
                self.load_argument(ARGUMENTS[*id]);
                self.extend(expr.ty);
            }
            Kind::Result => {
                self.bytes.extend([0x4c, 0x89, 0xd0]);
                self.extend(expr.ty);
            }
            Kind::Int(n) if expr.ty.is_integer() => self.immediate(*n),
            Kind::Bool(value) => self.immediate(i64::from(*value)),
            Kind::Cast(v) => {
                self.expr(v)?;
                self.cast(v.ty, expr.ty);
            }
            Kind::Neg(v) | Kind::Not(v) => {
                self.immediate(0);
                self.binary(if v.ty == Ty::Bool { Op::Eq } else { Op::Sub }, v.ty, v)?;
            }
            Kind::Binary(Op::And, a, b) => self.select(
                a,
                |out| out.expr(b),
                |out| {
                    out.immediate(0);
                    Ok(())
                },
            )?,
            Kind::Binary(Op::Or, a, b) => self.select(
                a,
                |out| {
                    out.immediate(1);
                    Ok(())
                },
                |out| out.expr(b),
            )?,
            Kind::Binary(op, a, b) => {
                self.expr(a)?;
                self.binary(*op, a.ty, b)?;
            }
            _ => {
                return Err(Diagnostic::new(
                    expr.pos,
                    "unsupported certified expression",
                ));
            }
        }
        Ok(())
    }

    fn select(
        &mut self,
        condition: &Expr,
        yes: impl FnOnce(&mut Self) -> Result<(), Diagnostic>,
        no: impl FnOnce(&mut Self) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        self.expr(condition)?;
        self.bytes
            .extend([0x48, 0x85, 0xc0, 0x0f, 0x84, 0, 0, 0, 0]); // test rax, rax; jz else
        let first = self.bytes.len();
        yes(self)?;
        self.bytes.extend([0xe9, 0, 0, 0, 0]); // jmp end
        let second = self.bytes.len();
        patch(&mut self.bytes, first)?;
        no(self)?;
        patch(&mut self.bytes, second)
    }

    fn extend(&mut self, ty: Ty) {
        match ty {
            Ty::I8 => self.bytes.extend([0x48, 0x0f, 0xbe, 0xc0]), // movsx rax,al
            Ty::I16 => self.bytes.extend([0x48, 0x0f, 0xbf, 0xc0]), // movsx rax,ax
            Ty::I32 => self.bytes.extend([0x48, 0x63, 0xc0]),      // movsxd rax,eax
            Ty::U32 => self.bytes.extend([0x89, 0xc0]),            // mov eax,eax
            Ty::U8 => self.bytes.extend([0x0f, 0xb6, 0xc0]),       // movzx eax,al
            Ty::U16 => self.bytes.extend([0x0f, 0xb7, 0xc0]),      // movzx eax,ax
            _ => {}
        }
    }

    fn cast(&mut self, source: Ty, target: Ty) {
        if source.signed() != target.signed() {
            self.bytes.extend([0x48, 0x85, 0xc0, 0x79, 2, 0x0f, 0x0b]); // test rax,rax; jns +2; ud2
        }
        self.check_width(target);
    }

    fn check_width(&mut self, target: Ty) {
        if narrow(target) {
            self.bytes.extend([0x49, 0x89, 0xc3]); // mov r11,rax
            self.extend(target);
            self.bytes.extend([0x4c, 0x39, 0xd8, 0x74, 2, 0x0f, 0x0b]); // cmp rax,r11; je +2; ud2
        }
    }

    fn immediate(&mut self, n: i64) {
        self.bytes.extend([0x48, 0xb8]);
        self.bytes.extend(n.to_le_bytes());
    }

    fn binary(&mut self, op: Op, lhs: Ty, b: &Expr) -> Result<(), Diagnostic> {
        self.push(None);
        self.expr(b)?;
        self.stack.pop();
        self.bytes.extend([0x49, 0x89, 0xc3, 0x58]); // mov r11, rax; pop rax
        match op {
            Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let cmov = match op {
                    Op::Eq => 0x44,
                    Op::Ne => 0x45,
                    Op::Lt if !lhs.signed() => 0x42,
                    Op::Ge if !lhs.signed() => 0x43,
                    Op::Le if !lhs.signed() => 0x46,
                    Op::Gt if !lhs.signed() => 0x47,
                    Op::Lt => 0x4c,
                    Op::Ge => 0x4d,
                    Op::Le => 0x4e,
                    Op::Gt => 0x4f,
                    _ => unreachable!(),
                };
                self.bytes.extend([0x4c, 0x39, 0xd8]); // cmp rax, r11
                self.immediate(0);
                self.bytes.extend([0x41, 0xbb, 1, 0, 0, 0]); // mov r11d, 1
                self.bytes.extend([0x49, 0x0f, cmov, 0xc3]);
                return Ok(());
            }
            Op::Div | Op::Rem => {
                self.bytes.push(0x52); // push rdx
                if !lhs.signed() {
                    self.bytes.extend([0x31, 0xd2, 0x49, 0xf7, 0xf3]); // xor edx,edx; div r11
                } else {
                    self.bytes.extend([0x48, 0x99, 0x49, 0xf7, 0xfb]); // cqo; idiv r11
                }
                if op == Op::Rem && narrow(lhs) && lhs.signed() {
                    // MIN % -1 traps on the quotient even though the remainder is zero.
                    self.check_width(lhs);
                    self.bytes.extend([0x48, 0x92]); // xchg rax,rdx
                } else if op == Op::Rem {
                    self.bytes.extend([0x48, 0x89, 0xd0]); // mov rax, rdx
                }
                self.bytes.push(0x5a);
                if op == Op::Div && lhs.signed() {
                    self.check_width(lhs);
                }
                return Ok(());
            }
            Op::Shl | Op::Shr => {
                self.bytes
                    .extend([0x49, 0x83, 0xfb, lhs.bits() as u8, 0x72, 2, 0x0f, 0x0b]); // cmp r11,width; jb +2; ud2
                self.bytes.extend([0x51, 0x4c, 0x89, 0xd9]); // push rcx; mov rcx,r11
                let opcode = match (op, lhs) {
                    (Op::Shl, _) => 0xe0,
                    (_, ty) if !ty.signed() => 0xe8, // shr rax, cl
                    _ => 0xf8,                       // sar rax, cl
                };
                self.bytes.extend([0x48, 0xd3, opcode, 0x59]);
                self.extend(lhs);
                return Ok(());
            }
            Op::BitAnd | Op::BitOr | Op::BitXor => {
                let opcode = match op {
                    Op::BitAnd => 0x21,
                    Op::BitOr => 0x09,
                    _ => 0x31,
                };
                self.bytes.extend([0x4c, opcode, 0xd8]);
                return Ok(());
            }
            Op::Add => self.bytes.extend([0x4c, 0x01, 0xd8]),
            Op::Sub => self.bytes.extend([0x4c, 0x29, 0xd8]),
            Op::Mul if !lhs.signed() => {
                self.bytes.extend([0x52, 0x49, 0xf7, 0xe3, 0x5a]); // push rdx; mul r11; pop rdx
            }
            Op::Mul => self.bytes.extend([0x49, 0x0f, 0xaf, 0xc3]),
            _ => return Err(Diagnostic::new(b.pos, "unsupported certified operation")),
        }
        let skip_trap = if lhs.signed() { 0x71 } else { 0x73 }; // jno or jae
        self.bytes.extend([skip_trap, 2, 0x0f, 0x0b]);
        self.check_width(lhs);
        Ok(())
    }
}
