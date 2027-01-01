//! Owners store a nullable pointer to a mapping. A borrow points to the owner slot.
use super::{Block, Builtin, Diagnostic, Emitter, Expr, Kind, Op, Stmt, rt};

fn nonempty(test: &Expr) -> Option<usize> {
    if let Kind::Binary(Op::Gt | Op::Ne, left, right) = &test.kind
        && matches!(right.kind, Kind::Int(0))
        && let Kind::Builtin(Builtin::VecLen, args) = &left.kind
        && let Kind::Borrow(id) = args[0].kind
    {
        Some(id)
    } else {
        None
    }
}

// Only inline scalar expressions and a single pop can run with a live cursor.
fn scan(expr: &Expr, pop: &mut Option<usize>) -> bool {
    match &expr.kind {
        Kind::Local(_) => expr.ty.is_integer() || expr.ty == super::Ty::Bool,
        Kind::Int(_) | Kind::Bool(_) | Kind::Unit => true,
        Kind::Not(inner) | Kind::Neg(inner) | Kind::Cast(inner) => scan(inner, pop),
        Kind::Binary(_, left, right) => scan(left, pop) && scan(right, pop),
        Kind::Builtin(Builtin::VecPop, args) if let Kind::Borrow(id) = args[0].kind => {
            pop.replace(id).is_none()
        }
        Kind::Builtin(Builtin::VecLen, args) => matches!(args[0].kind, Kind::Borrow(_)),
        _ => false,
    }
}

impl Emitter<'_> {
    pub(super) fn vector_loop(&mut self, test: &Expr, body: &Block) {
        let Some(id) = nonempty(test) else { return };
        let mut pop = None;
        let inline = body.stmts.iter().all(|stmt| match stmt {
            Stmt::Assign(_, e)
            | Stmt::Let(_, e)
            | Stmt::Eval(e)
            | Stmt::Assert(e)
            | Stmt::Return(e) => scan(e, &mut pop),
            _ => false,
        });
        if !inline || pop != Some(id) {
            return;
        }
        self.cursor = Some(id);
        self.mapping(id);
        self.bytes.extend([0x49, 0x89, 0xc0]); // mov r8, rax
        self.bytes.extend([0x45, 0x31, 0xc9]); // xor r9d, r9d
        self.bytes.extend([0x48, 0x85, 0xc0]); // test rax, rax
        self.bytes.extend([0x74, 3, 0x4c, 0x8b, 0x08]); // jz empty / mov r9, [rax]
    }

    fn mapping(&mut self, id: usize) {
        self.slot(0x8b, id);
        if self.function.locals[id].ty.is_vector_borrow() {
            self.bytes.extend([0x48, 0x8b, 0x00]); // mov rax, [rax]
        }
    }

    pub(super) fn vector(
        &mut self,
        builtin: Builtin,
        args: &[Expr],
        pos: usize,
    ) -> Result<(), Diagnostic> {
        use Builtin::*;
        if matches!(builtin, VecLen | VecPop | VecPush)
            && let Kind::Borrow(id) = args[0].kind
        {
            if self.cursor == Some(id) {
                match builtin {
                    VecLen => self.bytes.extend([0x4c, 0x89, 0xc8]), // mov rax, r9
                    VecPop => {
                        self.bytes.extend([0x49, 0xff, 0xc9]); // dec r9
                        self.bytes.extend([0x4d, 0x89, 0x08]); // mov [r8], r9
                        self.bytes.extend([0x4b, 0x8b, 0x44, 0xc8, 16]); // mov rax, [r8+8*r9+16]
                    }
                    _ => unreachable!(),
                }
                return Ok(());
            }
            return self.borrowed_vector(builtin, args, id, pos);
        }
        for arg in args {
            self.expr(arg)?;
            self.bytes.push(0x50);
        }
        // Restore arguments into rdi, rsi, rdx in reverse order.
        self.bytes
            .extend([0x5f, 0x5e, 0x5a][..args.len()].iter().rev());
        self.bytes.push(0xb9);
        self.source_position(pos);
        self.runtime(match builtin {
            VecLen => rt::VEC_LEN,
            VecPop => rt::VEC_POP,
            VecPush => rt::VEC_PUSH,
            VecGet => rt::VEC_GET,
            VecSet => rt::VEC_SET,
            _ => unreachable!(),
        });
        Ok(())
    }

    fn borrowed_vector(
        &mut self,
        op: Builtin,
        args: &[Expr],
        id: usize,
        pos: usize,
    ) -> Result<(), Diagnostic> {
        use Builtin::*;
        if op == VecPush {
            // The exclusive borrow keeps the owner slot stable across this expression.
            self.expr(&args[1])?;
            self.bytes.extend([0x48, 0x89, 0xc6]); // mov rsi, rax
        }
        self.mapping(id);
        self.bytes.extend([0x48, 0x85, 0xc0]); // test rax, rax
        if op == VecLen {
            // An empty owner is null. A live mapping starts with its length.
            self.bytes.extend([0x74, 3, 0x48, 0x8b, 0x00]); // jz empty / mov rax, [rax]
            return Ok(());
        }
        let unmapped = self.short_jump(0x74); // jz grow/empty
        self.bytes.extend([0x48, 0x8b, 0x08]); // mov rcx, [rax]
        let fast = if op == VecPush {
            self.bytes.extend([0x48, 0x8d, 0x14, 0xcd, 16, 0, 0, 0]); // lea rdx, [8*rcx+16]
            self.bytes.extend([0x48, 0x3b, 0x50, 8]); // cmp rdx, [rax+8]
            self.short_jump(0x72) // jb append
        } else {
            self.bytes.extend([0x48, 0x83, 0xe9, 1]); // sub rcx, 1
            self.short_jump(0x73) // no borrow: a last element exists
        };
        self.finish_jump(unmapped);
        self.borrow(id, 7); // rdi = &owner
        self.bytes.push(0xb9);
        self.source_position(pos);
        self.runtime(if op == VecPop {
            rt::VEC_POP
        } else {
            rt::VEC_PUSH
        });
        let done = self.short_jump(0xeb); // jmp end
        self.finish_jump(fast);
        if op == VecPush {
            self.bytes.extend([0x48, 0x89, 0x34, 0x10]); // mov [rax+rdx], rsi
            self.bytes.extend([0x48, 0xff, 0xc1, 0x48, 0x89, 0x08]); // inc rcx / mov [rax], rcx
        } else {
            self.bytes.extend([0x48, 0x89, 0x08]); // mov [rax], rcx
            self.bytes.extend([0x48, 0x8b, 0x44, 0xc8, 16]); // mov rax, [rax+8*rcx+16]
        }
        self.finish_jump(done);
        Ok(())
    }

    // Only skip fixed sequences of instructions, never a user expression.
    fn short_jump(&mut self, opcode: u8) -> usize {
        self.bytes.extend([opcode, 0]);
        self.bytes.len()
    }

    fn finish_jump(&mut self, end: usize) {
        self.bytes[end - 1] = i8::try_from(self.bytes.len() - end).unwrap() as u8;
    }
}
