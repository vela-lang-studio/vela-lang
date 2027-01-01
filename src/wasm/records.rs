//! Wasm GC records are immutable. Copies can share a reference until an update.
use super::{Body, Expr, I, Ty, module::value_type};
use crate::Diagnostic;

impl Body<'_> {
    fn record_index(&self, ty: Ty) -> u32 {
        let Ty::Record(id) = ty else {
            unreachable!("expected struct")
        };
        self.first_record + id as u32
    }

    fn spill(&mut self, ty: Ty) -> u32 {
        let slot = self.params + self.locals.len() as u32;
        self.locals.push(value_type(ty, self.first_record));
        self.emit(I::LocalSet(slot));
        slot
    }

    pub(super) fn get_field(&mut self, ty: Ty, index: usize) {
        self.emit(I::StructGet {
            struct_type_index: self.record_index(ty),
            field_index: index as u32,
        });
    }

    pub(super) fn construct(&mut self, ty: Ty, fields: &[(usize, Expr)]) -> Result<(), Diagnostic> {
        for (_, value) in fields {
            self.expr(value)?;
        }
        // StructNew takes declaration order. Reorder only after running all effects.
        if fields
            .iter()
            .enumerate()
            .any(|(slot, (index, _))| slot != *index)
        {
            let mut slots = vec![0; fields.len()];
            for (index, value) in fields.iter().rev() {
                slots[*index] = self.spill(value.ty);
            }
            for slot in slots {
                self.emit(I::LocalGet(slot));
            }
        }
        self.emit(I::StructNew(self.record_index(ty)));
        Ok(())
    }

    pub(super) fn update(
        &mut self,
        base: &Expr,
        index: usize,
        value: &Expr,
    ) -> Result<(), Diagnostic> {
        let Ty::Record(id) = base.ty else {
            unreachable!("expected struct")
        };
        self.expr(base)?;
        let old = self.spill(base.ty);
        for i in 0..self.records[id].fields.len() {
            if i == index {
                self.expr(value)?;
            } else {
                self.emit(I::LocalGet(old));
                self.get_field(base.ty, i);
            }
        }
        self.emit(I::StructNew(self.record_index(base.ty)));
        Ok(())
    }
}
