//! A slice shares the buffer and carries its own offset and length in elements.
use super::{Body, Diagnostic, Expr, I, I32, Ty, View, vector, wasm};

pub(super) fn declare(types: &mut wasm::TypeSection) -> u32 {
    let id = types.len();
    types
        .ty()
        .struct_([vector::BUFFER_TYPE, I32, I32].map(|ty| wasm::FieldType {
            element_type: wasm::StorageType::Val(ty),
            mutable: false,
        }));
    id
}

impl Body<'_> {
    pub(super) fn slice_field(&mut self, field_index: u32) {
        self.emit(I::StructGet {
            struct_type_index: self.ids.slice.expect("live slice"),
            field_index,
        });
    }

    pub(super) fn view(
        &mut self,
        view: &View,
        exclusive: bool,
        pos: usize,
    ) -> Result<(), Diagnostic> {
        self.expr(&view.base)?;
        let base = self.spill(view.base.ty);
        let relative = matches!(view.base.ty, Ty::Slice(_));
        let vector = view.base.ty.is_vector_borrow();
        if let Some(lo) = &view.start {
            self.expr(lo)?;
        } else {
            self.emit(I::I64Const(0));
        }
        let start = self.spill(Ty::I64);
        let load_len = |this: &mut Self| {
            this.emit(I::LocalGet(base));
            if relative {
                this.slice_field(2);
            } else if vector {
                this.emit(vector::LENGTH);
            } else {
                this.emit(I::ArrayLen);
            }
            this.emit(I::I64ExtendI32U);
        };
        if let Some(hi) = &view.end {
            self.expr(hi)?;
        } else {
            load_len(self);
        }
        let end = self.spill(Ty::I64);
        if view.start.is_some() || view.end.is_some() {
            self.seq(&[
                I::LocalGet(start),
                I::LocalGet(end),
                I::I64GtU,
                I::LocalGet(end),
            ]);
            load_len(self);
            self.seq(&[I::I64GtU, I::I32Or]);
            self.trap_if(pos, "slice out of bounds");
        }
        if let Some(limit) = view.limit() {
            self.seq(&[
                I::LocalGet(end),
                I::LocalGet(start),
                I::I64Sub,
                I::I64Const(limit),
                I::I64GtU,
            ]);
            self.trap_if(pos, "slice out of bounds");
        }
        if exclusive && matches!(view.base.ty, Ty::Array(_)) {
            // Distinct values may still share a GC buffer. A reborrow already has a unique one.
            let (id, root, fields) = view.place();
            self.emit(I::LocalGet(id as u32));
            self.replace(root, &fields, &mut |body| {
                let new = body.copy_array(view.base.ty);
                body.seq(&[I::LocalGet(new), I::LocalTee(base)]);
                Ok(())
            })?;
            self.emit(I::LocalSet(id as u32));
        }
        self.emit(I::LocalGet(base));
        if relative {
            self.slice_field(0);
        } else if vector {
            self.emit(vector::DATA);
        }
        self.seq(&[I::LocalGet(start), I::I32WrapI64]);
        if relative {
            self.emit(I::LocalGet(base));
            self.slice_field(1);
            self.emit(I::I32Add);
        }
        self.seq(&[
            I::LocalGet(end),
            I::LocalGet(start),
            I::I64Sub,
            I::I32WrapI64,
            I::StructNew(self.ids.slice.expect("live slice")),
        ]);
        Ok(())
    }

    pub(super) fn slice_index(
        &mut self,
        ty: Ty,
        index: &Expr,
        pos: usize,
    ) -> Result<(), Diagnostic> {
        let base = self.spill(ty);
        self.emit(I::LocalGet(base));
        self.slice_field(0);
        self.expr(index)?;
        self.seq(&[I::LocalTee(self.temp), I::LocalGet(base)]);
        self.slice_field(2);
        self.seq(&[I::I64ExtendI32U, I::I64GeU]);
        self.trap_if(pos, "array index out of bounds");
        self.seq(&[I::LocalGet(self.temp), I::I32WrapI64, I::LocalGet(base)]);
        self.slice_field(1);
        self.emit(I::I32Add);
        Ok(())
    }
}
