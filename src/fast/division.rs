use super::{Emitter, Op, Ty, rt};

impl Emitter<'_> {
    pub(super) fn positive_divisor(&mut self, op: Op, d: i64) {
        if d == 1 {
            if op == Op::Rem {
                self.bytes.extend([0x31, 0xc0]); // xor eax, eax
            }
            return;
        }

        // Round the reciprocal strictly upward so every negative dividend
        // needs the same correction, including exact multiples of d.
        let shift = (d - 1).ilog2();
        let factor = (1u128 << (64 + shift)) / d as u128 + 1;
        debug_assert!((1 << 63..1 << 64).contains(&factor));
        self.bytes.extend([0x48, 0x89, 0xc1]); // mov rcx, rax
        self.immediate(2, factor as i64);
        // Signed imul uses factor - 2^64. Restore the missing high word.
        self.bytes.extend([0x48, 0xf7, 0xea, 0x48, 0x01, 0xca]); // imul rdx / add rdx, rcx
        self.bytes.extend([0x48, 0x89, 0xc8, 0x48, 0xc1, 0xe8, 63]); // mov rax, rcx / shr rax, 63
        self.bytes.extend([0x48, 0xc1, 0xfa, shift as u8]); // sar rdx, shift
        self.bytes.extend([0x48, 0x01, 0xd0]); // add rax, rdx
        if op == Op::Rem {
            // q*d is between the dividend and zero. The subtraction also fits.
            if let Ok(small) = i32::try_from(d) {
                self.bytes.extend([0x48, 0x69, 0xc0]); // imul rax, rax, imm32
                self.bytes.extend(small.to_le_bytes());
            } else {
                self.immediate(2, d);
                self.bytes.extend([0x48, 0x0f, 0xaf, 0xc2]); // imul rax, rdx
            }
            self.bytes.extend([0x48, 0x29, 0xc1, 0x48, 0x89, 0xc8]); // sub rcx, rax / mov rax, rcx
        }
    }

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
