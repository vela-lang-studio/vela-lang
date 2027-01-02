//! Each aggregate local owns space in the frame. RAX points to a read-only value.
//! Parameters borrow that address for one call, and the caller owns result storage.
use super::{Diagnostic, Emitter, Expr, FieldPath, Ty, rt};
use crate::ir::Array;

impl Emitter<'_> {
    pub(super) fn storage(&mut self, bytes: u32) -> Result<i32, Diagnostic> {
        self.frame_size = self
            .frame_size
            .checked_add(bytes)
            .and_then(|n| n.checked_next_multiple_of(8))
            .filter(|&n| n <= i32::MAX as u32)
            .ok_or_else(|| Diagnostic::new(self.function.pos, "native frame too large"))?;
        self.peak = self.peak.max(self.frame_size);
        Ok(-(self.frame_size as i32))
    }

    pub(super) fn address(&mut self, offset: i32) {
        self.bytes.extend([0x48, 0x8d, 0x85]); // lea rax, [rbp + disp32]
        self.bytes.extend(offset.to_le_bytes());
    }

    pub(super) fn record_slots(&mut self) -> Result<(), Diagnostic> {
        let f = self.function;
        for (index, local) in f.locals.iter().enumerate().skip(f.params) {
            if let Some(size) = self.program.aggregate_size(local.ty) {
                let offset = self.storage(size)?;
                self.address(offset);
                self.slot(0x89, index);
            }
        }
        if f.ret.is_aggregate() {
            // After the saved frame pointer, return address and ordinary arguments.
            self.bytes.extend([0x48, 0x8b, 0x85]);
            self.bytes.extend(((f.params as u32 + 2) * 8).to_le_bytes());
            self.slot(0x89, f.locals.len());
        }
        Ok(())
    }

    pub(super) fn store(&mut self, id: usize, ty: Ty) {
        if let Some(size) = self.program.aggregate_size(ty) {
            self.bytes.extend([0x48, 0x89, 0xc6]); // mov rsi, rax
            self.slot(0x8b, id);
            self.copy(size);
        } else {
            self.slot(0x89, id);
        }
    }

    pub(super) fn snapshot(&mut self, ty: Ty) -> Result<(), Diagnostic> {
        let size = self.program.aggregate_size(ty).expect("aggregate argument");
        let offset = self.storage(size)?;
        self.bytes.extend([0x48, 0x89, 0xc6]); // mov rsi,rax
        self.address(offset);
        self.copy(size);
        Ok(())
    }

    fn copy(&mut self, size: u32) {
        self.bytes.extend([0x48, 0x89, 0xc7, 0xb9]); // mov rdi, rax / mov ecx, size
        self.bytes.extend(size.to_le_bytes());
        self.bytes.extend([0xf3, 0xa4]); // rep movsb
    }

    pub(super) fn get_field(&mut self, ty: Ty, index: usize) {
        let field = &self.program.record(ty).fields[index];
        self.load_at(field.ty, field.offset);
    }

    pub(super) fn load_at(&mut self, ty: Ty, offset: u32) {
        if ty.is_aggregate() {
            self.bytes.extend([0x48, 0x8d]); // lea rax
        } else {
            self.load_integer(ty, false);
        }
        self.bytes.push(0x80); // rax, [rax + disp32]
        self.bytes.extend(offset.to_le_bytes());
    }

    // Load into rax. A 32-bit destination already zero-extends to 64 bits.
    pub(super) fn load_integer(&mut self, ty: Ty, high_address_regs: bool) {
        let wide = ty.signed() || ty.bits() == 64;
        if wide || high_address_regs {
            let rex = 0x40 | (u8::from(wide) << 3) | if high_address_regs { 3 } else { 0 };
            self.bytes.push(rex);
        }
        self.bytes.extend_from_slice(match ty {
            Ty::I8 => &[0x0f, 0xbe],
            Ty::U8 => &[0x0f, 0xb6],
            Ty::I16 => &[0x0f, 0xbf],
            Ty::U16 => &[0x0f, 0xb7],
            Ty::I32 => &[0x63],
            Ty::U32 | Ty::I64 | Ty::U64 => &[0x8b],
            _ => unreachable!("expected an integer"),
        });
    }

    fn set_field(&mut self, target: i32, ty: Ty) {
        if let Some(size) = self.program.aggregate_size(ty) {
            self.bytes.extend([0x48, 0x89, 0xc6]);
            self.address(target);
            self.copy(size);
            return;
        }
        // Store the exact field width at [rbp + base + field offset].
        let store: &[u8] = match ty.bits() {
            8 => &[0x88, 0x85],
            16 => &[0x66, 0x89, 0x85],
            32 => &[0x89, 0x85],
            64 => &[0x48, 0x89, 0x85],
            _ => unreachable!("expected integer field"),
        };
        self.bytes.extend(store);
        self.bytes.extend(target.to_le_bytes());
    }

    pub(super) fn array(&mut self, a: Array, elements: &[Expr]) -> Result<(), Diagnostic> {
        let base = self.storage(a.size())?;
        if elements.len() == 1 && a.count > 1 {
            self.expr(&elements[0])?;
            self.bytes.extend([0x48, 0x8d, 0xbd]); // lea rdi, [rbp + base]
            self.bytes.extend(base.to_le_bytes());
            self.bytes.push(0xb9);
            self.bytes.extend(a.count.to_le_bytes());
            let repeat: &[u8] = match a.align() {
                1 => &[0xf3, 0xaa], // rep stosb
                2 => &[0xf3, 0x66, 0xab],
                4 => &[0xf3, 0xab],
                8 => &[0xf3, 0x48, 0xab],
                _ => unreachable!("integer element width"),
            };
            self.bytes.extend(repeat);
        } else {
            for (i, e) in elements.iter().enumerate() {
                self.expr(e)?;
                self.set_field(base + (i as i32) * a.align() as i32, e.ty);
            }
        }
        self.address(base);
        Ok(())
    }

    pub(super) fn index_address(
        &mut self,
        index: &Expr,
        pos: usize,
        a: Array,
    ) -> Result<(), Diagnostic> {
        self.bytes.push(0x50); // preserve base across calls in the index
        self.expr(index)?;
        self.bytes.extend([0x48, 0x3d]); // cmp rax, count
        self.bytes.extend(a.count.to_le_bytes());
        self.trap(0x83, pos, rt::ARRAY_BOUNDS);
        let scale = a.align().trailing_zeros() as u8;
        self.bytes
            .extend([0x59, 0x48, 0x8d, 0x04, (scale << 6) | 1]); // pop rcx / lea rax, [rcx + rax*scale]
        Ok(())
    }

    pub(super) fn view(&mut self, view: &super::View, pos: usize) -> Result<(), Diagnostic> {
        let descriptor = self.storage(16)?;
        self.expr(&view.base)?;
        match view.base.ty {
            Ty::Array(_) => self.bytes.push(0x50),
            Ty::Slice(_) => self.bytes.extend([0xff, 0x70, 8, 0xff, 0x30]), // push length / data
            Ty::VectorRef(_) => self.save_vector_elements(),
            _ => unreachable!("type-checked slice"),
        }
        if let Some(lo) = &view.start {
            self.expr(lo)?;
            self.bytes.push(0x50);
        } else {
            self.bytes.extend([0x6a, 0]);
        }
        if let Some(hi) = &view.end {
            self.expr(hi)?;
        } else if let Ty::Array(a) = view.base.ty {
            self.immediate(0, i64::from(a.count));
        } else {
            self.bytes.extend([0x48, 0x8b, 0x44, 0x24, 16]); // saved length
        }
        self.bytes.extend([0x59, 0x5a]); // begin in rcx, base in rdx, end in rax
        if !matches!(view.base.ty, Ty::Array(_)) {
            self.bytes.push(0x5e); // pop rsi (length)
        }
        if view.start.is_some() || view.end.is_some() {
            self.bytes.extend([0x48, 0x39, 0xc1]); // cmp rcx, rax
            self.trap(0x87, pos, rt::SLICE_BOUNDS);
            if let Ty::Array(a) = view.base.ty {
                self.bytes.extend([0x48, 0x3d]);
                self.bytes.extend(a.count.to_le_bytes());
            } else {
                self.bytes.extend([0x48, 0x39, 0xf0]); // cmp rax, rsi
            }
            self.trap(0x87, pos, rt::SLICE_BOUNDS);
        }
        let scale = (view.item().bits() / 8).trailing_zeros() as u8;
        self.bytes.extend([0x48, 0x29, 0xc8]); // sub rax,rcx
        if let Some(limit) = view.limit() {
            self.bytes.extend([0x48, 0x3d]); // cmp rax, maximum number of elements
            self.bytes.extend((limit as u32).to_le_bytes());
            self.trap(0x87, pos, rt::SLICE_BOUNDS);
        }
        self.bytes.extend([0x48, 0x8d, 0x14, (scale << 6) | 0x0a]); // lea rdx,[rdx+rcx*scale]
        self.bytes.extend([0x48, 0x89, 0x95]);
        self.bytes.extend(descriptor.to_le_bytes());
        self.bytes.extend([0x48, 0x89, 0x85]);
        self.bytes.extend((descriptor + 8).to_le_bytes());
        self.address(descriptor);
        Ok(())
    }

    pub(super) fn slice_address(
        &mut self,
        index: &Expr,
        pos: usize,
        element: Ty,
    ) -> Result<(), Diagnostic> {
        self.bytes.push(0x50);
        self.expr(index)?;
        self.bytes.extend([0x59, 0x48, 0x3b, 0x41, 8]); // pop rcx / cmp rax, [rcx + 8]
        self.trap(0x83, pos, rt::ARRAY_BOUNDS);
        let scale = (element.bits() / 8).trailing_zeros() as u8;
        self.bytes
            .extend([0x48, 0x8b, 0x09, 0x48, 0x8d, 0x04, (scale << 6) | 1]);
        Ok(())
    }

    pub(super) fn construct(&mut self, ty: Ty, fields: &[(usize, Expr)]) -> Result<(), Diagnostic> {
        let record = self.program.record(ty);
        let offset = self.storage(record.size)?;
        for (index, value) in fields {
            self.expr(value)?;
            self.set_field(offset + record.fields[*index].offset as i32, value.ty);
        }
        self.address(offset);
        Ok(())
    }

    pub(super) fn update(
        &mut self,
        id: usize,
        path: &FieldPath,
        value: &Expr,
    ) -> Result<(), Diagnostic> {
        // Only mutable locals are writable. Each has its own frame storage.
        self.slot(0x8b, id);
        if path.offset != 0 {
            self.bytes.extend([0x48, 0x05]); // add rax, field offset
            self.bytes.extend(path.offset.to_le_bytes());
        }
        if let Some(e) = &path.element {
            if let Ty::Array(array) = e.container {
                self.index_address(&e.index, e.pos, array)?;
            } else {
                self.slice_address(&e.index, e.pos, value.ty)?;
            }
        }
        self.bytes.push(0x50);
        self.expr(value)?;
        if let Some(size) = self.program.aggregate_size(value.ty) {
            self.bytes.extend([0x48, 0x89, 0xc6, 0x58]); // mov rsi, rax / pop rax
            self.copy(size);
        } else {
            self.bytes.push(0x59); // pop rcx
            let store: &[u8] = match value.ty.bits() {
                8 => &[0x88, 0x01],
                16 => &[0x66, 0x89, 0x01],
                32 => &[0x89, 0x01],
                64 => &[0x48, 0x89, 0x01],
                _ => unreachable!("expected integer field"),
            };
            self.bytes.extend(store);
        }
        Ok(())
    }
}
