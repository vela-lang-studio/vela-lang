use super::{Emitter, Op, Ty, rt};

impl Emitter<'_> {
    pub(super) fn divide(&mut self, op: Op, ty: Ty, pos: usize) {
        self.bytes.extend([0x48, 0x85, 0xc9]); // test rcx, rcx
        self.trap(0x84, pos, rt::ZERO);
        let mut done = None;
        if ty.bits() == 64 {
            // Use a 32-bit divide only if both high halves are zero.
            self.bytes.extend([0x48, 0x89, 0xc2, 0x48, 0x09, 0xca]); // mov rdx, rax / or rdx, rcx
            self.bytes.extend([0x48, 0xc1, 0xea, 0x20]); // shr rdx, 32
            let wide = self.branch(&[0x0f, 0x85]);
            // Break the divide's dependence on the preceding width check.
            self.bytes.extend([0x31, 0xd2, 0xf7, 0xf1]); // xor edx, edx / div ecx
            done = Some(self.branch(&[0xe9]));
            self.patch(wide, self.bytes.len());
        }
        if ty.signed() {
            self.bytes.extend([0x48, 0x83, 0xf9, 0xff]); // cmp rcx, -1
            let divide = self.branch(&[0x0f, 0x85]);
            self.bytes.extend([0x48, 0xba]);
            self.bytes.extend((ty.min() as i64).to_le_bytes());
            self.bytes.extend([0x48, 0x39, 0xd0]); // cmp rax, rdx
            self.trap(0x84, pos, rt::OVERFLOW);
            self.patch(divide, self.bytes.len());
            self.bytes.extend([0x48, 0x99, 0x48, 0xf7, 0xf9]); // cqo / idiv rcx
        } else {
            self.bytes.extend([0x31, 0xd2, 0x48, 0xf7, 0xf1]); // xor edx, edx / div rcx
        }
        if let Some(done) = done {
            self.patch(done, self.bytes.len());
        }
        if op == Op::Rem {
            self.bytes.extend([0x48, 0x89, 0xd0]);
        }
    }
}
