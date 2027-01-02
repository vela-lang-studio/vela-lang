//! Owners store a nullable pointer to a mapping. A borrow points to the owner slot.
use super::{Block, Builtin, Diagnostic, Emitter, Expr, Kind, Op, Stmt, Ty, rt};

// The SIB scale selects the element size. Every mapping is page-aligned with
// a 16-byte header, so a starting offset below capacity fits one full element.
fn scale(item: Ty) -> u8 {
    ((item.bits() / 8).trailing_zeros() as u8) << 6
}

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

// R8 holds the mapping, R9 its length, and R10 its capacity on append.
// Inline scalar emitters must leave them live. Never cross a call except
// the append slow path, which reloads all three from the owner's slot.
fn scan(expr: &Expr, action: &mut Option<(Builtin, usize)>) -> bool {
    match &expr.kind {
        Kind::Local(_) => expr.ty.is_integer() || expr.ty == super::Ty::Bool,
        Kind::Int(_) | Kind::Bool(_) | Kind::Unit => true,
        Kind::Not(inner) | Kind::Neg(inner) | Kind::Cast(inner) => scan(inner, action),
        Kind::Binary(_, left, right) => scan(left, action) && scan(right, action),
        Kind::Builtin(op @ (Builtin::VecPop | Builtin::VecPush), args)
            if let Kind::Borrow(id) = args[0].kind =>
        {
            action.replace((*op, id)).is_none() && args[1..].iter().all(|e| scan(e, action))
        }
        Kind::Builtin(Builtin::VecLen, args) => matches!(args[0].kind, Kind::Borrow(_)),
        _ => false,
    }
}

impl Emitter<'_> {
    // RAX points to an owner slot. Save the current length below the data
    // address while the bounds are evaluated. An unallocated vector has both zero.
    pub(super) fn save_vector_elements(&mut self) {
        self.bytes.extend([0x48, 0x8b, 0x00]); // mov rax, [rax]
        self.bytes.extend([0x31, 0xc9, 0x48, 0x85, 0xc0]); // xor ecx, ecx / test rax, rax
        self.bytes.extend([0x74, 7]); // jz save
        self.bytes.extend([0x48, 0x8b, 0x08]); // mov rcx, [rax]
        self.bytes.extend([0x48, 0x83, 0xc0, 16]); // add rax, header bytes
        self.bytes.extend([0x51, 0x50]); // push rcx / push rax
    }

    pub(super) fn vector_loop(&mut self, test: &Expr, body: &Block) {
        let mut action = None;
        if !scan(test, &mut action) || action.is_some() {
            return;
        }
        let inline = body.stmts.iter().all(|stmt| match stmt {
            Stmt::Assign(_, e)
            | Stmt::Let(_, e)
            | Stmt::Eval(e)
            | Stmt::Assert(e)
            | Stmt::Return(e) => scan(e, &mut action),
            _ => false,
        });
        let Some((op, id)) = action else { return };
        if !inline || (op == Builtin::VecPop && nonempty(test) != Some(id)) {
            return;
        }
        self.cursor = Some(id);
        self.load_cursor(id, op == Builtin::VecPush, true);
    }

    fn load_cursor(&mut self, id: usize, capacity: bool, nullable: bool) {
        self.mapping(id);
        self.bytes.extend([0x49, 0x89, 0xc0]); // mov r8, rax
        let empty = nullable.then(|| {
            self.bytes.extend([0x45, 0x31, 0xc9]); // xor r9d, r9d
            if capacity {
                self.bytes.extend([0x45, 0x31, 0xd2]); // xor r10d, r10d
            }
            self.bytes.extend([0x48, 0x85, 0xc0]); // test rax, rax
            self.short_jump(0x74)
        });
        self.bytes.extend([0x4c, 0x8b, 0x08]); // mov r9, [rax]
        if capacity {
            self.bytes.extend([0x4c, 0x8b, 0x50, 8]); // mov r10, [rax+8]
        }
        if let Some(done) = empty {
            self.finish_jump(done);
        }
    }

    // An empty or full mapping grows before the store. The common i64 path
    // uses the same runtime entry as the bootstrapped compiler.
    fn grow_and_push(&mut self, id: usize, item: Ty, pos: usize) {
        self.borrow(id, 7);
        self.bytes.push(0xb9);
        self.source_position(pos);
        if item.bits() == 64 {
            self.runtime(rt::VEC_PUSH);
        } else {
            self.runtime(rt::VEC_GROW);
            self.store_vector(item, 0x40); // mov [rax+rcx*width+16], sil/si/esi
            self.bytes.extend([0x74, scale(item) | 8, 16]);
            self.bytes.extend([0x48, 0xff, 0x00]); // inc qword ptr [rax]
        }
    }

    // The byte register sil requires a REX prefix even when no register is high.
    fn store_vector(&mut self, item: Ty, rex: u8) {
        if item.bits() == 16 {
            self.bytes.push(0x66);
        }
        self.bytes
            .push(if item.bits() == 64 { rex | 8 } else { rex });
        self.bytes.push(if item.bits() == 8 { 0x88 } else { 0x89 });
    }

    fn append(&mut self, id: usize, item: Ty, pos: usize) {
        self.bytes
            .extend([0x4a, 0x8d, 0x14, scale(item) | 0x0d, 16, 0, 0, 0]); // lea rdx, [r9*width+16]
        self.bytes.extend([0x4c, 0x39, 0xd2]); // cmp rdx, r10
        let fast = self.short_jump(0x72); // jb append
        self.bytes.extend([0x48, 0x89, 0xc6]); // mov rsi, rax
        self.grow_and_push(id, item, pos);
        // A successful append updates the owner slot and may relocate the mapping.
        self.load_cursor(id, true, false);
        let done = self.short_jump(0xeb);
        self.finish_jump(fast);
        self.store_vector(item, 0x41);
        self.bytes.extend([0x04, 0x10]); // mov [r8+rdx], al/ax/eax/rax
        self.bytes.extend([0x49, 0xff, 0xc1]); // inc r9
        self.bytes.extend([0x4d, 0x89, 0x08]); // mov [r8], r9
        self.finish_jump(done);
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
        let item = args[0].ty.sequence_element();
        if matches!(builtin, VecLen | VecPop | VecPush)
            && let Kind::Borrow(id) = args[0].kind
        {
            if self.cursor == Some(id) {
                match builtin {
                    VecLen => self.bytes.extend([0x4c, 0x89, 0xc8]), // mov rax, r9
                    VecPush => {
                        self.expr(&args[1])?;
                        self.append(id, item, pos);
                    }
                    VecPop => {
                        self.bytes.extend([0x49, 0xff, 0xc9]); // dec r9
                        self.bytes.extend([0x4d, 0x89, 0x08]); // mov [r8], r9
                        self.load_integer(item, true);
                        self.bytes.extend([0x44, scale(item) | 8, 16]); // [r8+r9*width+16]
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
        match builtin {
            VecLen => self.runtime(rt::VEC_LEN),
            VecGet if item.bits() == 64 => self.runtime(rt::VEC_GET),
            VecSet if item.bits() == 64 => self.runtime(rt::VEC_SET),
            VecGet => {
                self.runtime(rt::VEC_INDEX);
                self.load_integer(item, false);
                self.bytes.extend([0x44, scale(item) | 0x30, 16]); // [rax+rsi*width+16]
            }
            VecSet => {
                self.runtime(rt::VEC_INDEX);
                self.store_vector(item, 0x40);
                self.bytes.extend([0x54, scale(item) | 0x30, 16]); // mov [rax+rsi*width+16], dl/dx/edx
            }
            _ => unreachable!("push and pop require an exclusive owner slot"),
        }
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
        let item = args[0].ty.sequence_element();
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
            self.bytes
                .extend([0x48, 0x8d, 0x14, scale(item) | 0x0d, 16, 0, 0, 0]); // lea rdx, [rcx*width+16]
            self.bytes.extend([0x48, 0x3b, 0x50, 8]); // cmp rdx, [rax+8]
            self.short_jump(0x72) // jb append
        } else {
            self.bytes.extend([0x48, 0x83, 0xe9, 1]); // sub rcx, 1
            self.short_jump(0x73) // no borrow: a last element exists
        };
        self.finish_jump(unmapped);
        if op == VecPop {
            // Only the empty case reaches the runtime trap.
            self.borrow(id, 7);
            self.bytes.push(0xb9);
            self.source_position(pos);
            self.runtime(rt::VEC_POP);
        } else {
            self.grow_and_push(id, item, pos);
        }
        let done = self.short_jump(0xeb); // jmp end
        self.finish_jump(fast);
        if op == VecPush {
            self.store_vector(item, 0x40);
            self.bytes.extend([0x34, 0x10]); // mov [rax+rdx], sil/si/esi/rsi
            self.bytes.extend([0x48, 0xff, 0xc1, 0x48, 0x89, 0x08]); // inc rcx / mov [rax], rcx
        } else {
            self.bytes.extend([0x48, 0x89, 0x08]); // mov [rax], rcx
            self.load_integer(item, false);
            self.bytes.extend([0x44, scale(item) | 8, 16]); // [rax+rcx*width+16]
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
