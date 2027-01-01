//! Local owners store a nullable pointer to [length, mapped bytes, elements...].
use super::{Builtin, Diagnostic, Emitter, Expr, Kind, Ty, rt};

impl Emitter<'_> {
    pub(super) fn vector(
        &mut self,
        builtin: Builtin,
        args: &[Expr],
        pos: usize,
    ) -> Result<(), Diagnostic> {
        use Builtin::*;
        if matches!(builtin, VecLen | VecPop | VecPush)
            && let Kind::Borrow(id) = args[0].kind
            && self.function.locals[id].ty == Ty::Vector
        {
            return self.local_vector(builtin, args, id, pos);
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

    fn local_vector(
        &mut self,
        op: Builtin,
        args: &[Expr],
        id: usize,
        pos: usize,
    ) -> Result<(), Diagnostic> {
        use Builtin::*;
        if op == VecPush {
            // The first operand is a fixed frame address, exclusively borrowed.
            // Materialize that address only if the runtime needs to grow the mapping.
            self.expr(&args[1])?;
            self.bytes.extend([0x48, 0x89, 0xc6]); // mov rsi, rax
        }
        self.slot(0x8b, id);
        self.bytes.extend([0x48, 0x85, 0xc0]); // test rax, rax
        if op == VecLen {
            // An empty owner is null. A live mapping starts with its length.
            self.bytes.extend([0x74, 3, 0x48, 0x8b, 0x00]); // jz empty / mov rax, [rax]
            return Ok(());
        }
        let unmapped = self.branch(&[0x0f, 0x84]);
        self.bytes.extend([0x48, 0x8b, 0x08]); // mov rcx, [rax]
        let slow;
        if op == VecPush {
            self.bytes.extend([0x48, 0x8d, 0x14, 0xcd, 16, 0, 0, 0]); // lea rdx, [8*rcx+16]
            self.bytes.extend([0x48, 0x3b, 0x50, 8]); // cmp rdx, [rax+8]
            slow = self.branch(&[0x0f, 0x83]);
            self.bytes.extend([0x48, 0x89, 0x34, 0x10]); // mov [rax+rdx], rsi
            self.bytes.extend([0x48, 0xff, 0xc1, 0x48, 0x89, 0x08]); // inc rcx / mov [rax], rcx
        } else {
            self.bytes.extend([0x48, 0x85, 0xc9]); // test rcx, rcx
            slow = self.branch(&[0x0f, 0x84]);
            self.bytes.extend([0x48, 0xff, 0xc9, 0x48, 0x89, 0x08]); // dec rcx / mov [rax], rcx
            self.bytes.extend([0x48, 0x8b, 0x44, 0xc8, 16]); // mov rax, [rax+8*rcx+16]
        }
        let done = self.branch(&[0xe9]);
        self.patch(unmapped, self.bytes.len());
        self.patch(slow, self.bytes.len());
        self.frame(0x8d, id, 7); // lea rdi, owner
        self.bytes.push(0xb9);
        self.source_position(pos);
        self.runtime(if op == VecPop {
            rt::VEC_POP
        } else {
            rt::VEC_PUSH
        });
        self.patch(done, self.bytes.len());
        Ok(())
    }
}
