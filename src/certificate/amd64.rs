use super::otherwise;
use crate::{Diagnostic, ir::*};

pub(super) fn encode(f: &Function) -> Result<Vec<u8>, Diagnostic> {
    let mut emitter = Emitter {
        bytes: vec![],
        stack: vec![],
        params: f.params,
    };
    emitter.predicates(&f.requires)?;
    emitter.block(&f.body.stmts)?;
    if !f.ensures.is_empty() {
        emitter.bytes.extend([0x49, 0x89, 0xc2]); // mov r10, rax
        emitter.predicates(&f.ensures)?;
        emitter.bytes.extend([0x4c, 0x89, 0xd0]); // mov rax, r10
    }
    emitter.bytes.push(0xc3);
    Ok(emitter.bytes)
}

struct Emitter {
    bytes: Vec<u8>,
    // A saved operand takes the same space as a bound variable.
    stack: Vec<Option<usize>>,
    params: usize,
}

impl Emitter {
    fn block(&mut self, body: &[Stmt]) -> Result<(), Diagnostic> {
        match body {
            [Stmt::Return(v)] => self.expr(v),
            [Stmt::Let(id, value) | Stmt::Assign(id, value), rest @ ..] => {
                self.expr(value)?;
                self.bytes.push(0x50);
                self.stack.push(Some(*id));
                self.block(rest)?;
                self.stack.pop();
                self.bytes.extend([0x41, 0x5b]); // pop r11
                Ok(())
            }
            [Stmt::Assert(c), rest @ ..] => self.select(
                c,
                |out| out.block(rest),
                |out| {
                    out.bytes.extend([0x0f, 0x0b]);
                    Ok(())
                },
            ),
            [Stmt::If(c, yes, no), rest @ ..] => self.select(
                c,
                |out| out.block(&yes.stmts),
                |out| out.block(otherwise(no, rest)?),
            ),
            _ => Err(Diagnostic::tool("unsupported certified function body")),
        }
    }

    fn predicates(&mut self, list: &[Expr]) -> Result<(), Diagnostic> {
        for e in list {
            self.expr(e)?;
            self.bytes
                .extend([0x48, 0x85, 0xc0, 0x75, 0x02, 0x0f, 0x0b]); // test rax, rax; jnz +2; ud2
        }
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            Kind::Local(id) if *id >= self.params => {
                let index = self
                    .stack
                    .iter()
                    .rev()
                    .position(|slot| *slot == Some(*id))
                    .ok_or_else(|| Diagnostic::new(expr.pos, "missing certified binding"))?;
                let offset = i32::try_from(8 * index)
                    .map_err(|_| Diagnostic::new(expr.pos, "certified stack offset too large"))?;
                self.bytes.extend([0x48, 0x8b, 0x84, 0x24]); // mov rax,[rsp+disp32]
                self.bytes.extend(offset.to_le_bytes());
            }
            Kind::Local(id) => {
                let reg = [7, 6, 2, 1, 8, 9][*id];
                self.bytes.extend([
                    if reg >= 8 { 0x4c } else { 0x48 },
                    0x89,
                    0xc0 | (reg & 7) << 3,
                ]);
            }
            Kind::Result => self.bytes.extend([0x4c, 0x89, 0xd0]),
            Kind::Int(n) if expr.ty == Ty::I64 => self.immediate(*n),
            Kind::Bool(value) => self.immediate(i64::from(*value)),
            Kind::Neg(v) | Kind::Not(v) => {
                self.immediate(0);
                self.binary(if v.ty == Ty::I64 { Op::Sub } else { Op::Eq }, v)?;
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
                self.binary(*op, b)?;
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
        fn patch(bytes: &mut [u8], next: usize) -> Result<(), Diagnostic> {
            let displacement = i32::try_from(bytes.len() - next)
                .map_err(|_| Diagnostic::tool("certified branch too large"))?;
            bytes[next - 4..next].copy_from_slice(&displacement.to_le_bytes());
            Ok(())
        }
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

    fn immediate(&mut self, n: i64) {
        self.bytes.extend([0x48, 0xb8]);
        self.bytes.extend(n.to_le_bytes());
    }

    fn binary(&mut self, op: Op, b: &Expr) -> Result<(), Diagnostic> {
        self.bytes.push(0x50);
        self.stack.push(None);
        self.expr(b)?;
        self.stack.pop();
        self.bytes.extend([0x49, 0x89, 0xc3, 0x58]); // mov r11, rax; pop rax
        match op {
            Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let cmov = match op {
                    Op::Eq => 0x44,
                    Op::Ne => 0x45,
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
                self.bytes.extend([0x52, 0x48, 0x99, 0x49, 0xf7, 0xfb]); // push rdx; cqo; idiv r11
                if op == Op::Rem {
                    self.bytes.extend([0x48, 0x89, 0xd0]); // mov rax, rdx
                }
                self.bytes.push(0x5a);
                return Ok(());
            }
            Op::Shl | Op::Shr => {
                self.bytes
                    .extend([0x49, 0x83, 0xfb, 64, 0x72, 2, 0x0f, 0x0b]); // cmp r11,64; jb +2; ud2
                self.bytes.extend([0x51, 0x4c, 0x89, 0xd9]); // push rcx; mov rcx,r11
                self.bytes
                    .extend([0x48, 0xd3, if op == Op::Shl { 0xe0 } else { 0xf8 }, 0x59]);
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
            Op::Mul => self.bytes.extend([0x49, 0x0f, 0xaf, 0xc3]),
            _ => return Err(Diagnostic::new(b.pos, "unsupported certified operation")),
        }
        self.bytes.extend([0x71, 0x02, 0x0f, 0x0b]); // jno +2; ud2
        Ok(())
    }
}
