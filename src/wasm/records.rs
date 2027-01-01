//! Wasm GC records are immutable. Copies can share a reference until an update.
use super::{Body, Expr, I, Record, Ty, module::TypeIds, wasm};
use crate::Diagnostic;

pub(super) fn declare(
    types: &mut wasm::TypeSection,
    records: &[Record],
    live: Vec<bool>,
    ids: &mut TypeIds,
) -> Result<(), Diagnostic> {
    for (id, record) in records.iter().enumerate() {
        if !live[id] {
            continue;
        }
        if record.fields.len() > 10_000 {
            return Err(Diagnostic::tool(format!(
                "Wasm runtime struct '{}' exceeds 10000 fields",
                record.name
            )));
        }
        ids.records[id] = Some(types.len());
        types
            .ty()
            .struct_(record.fields.iter().map(|field| wasm::FieldType {
                element_type: wasm::StorageType::Val(ids.value(field.ty)),
                mutable: false,
            }));
    }
    Ok(())
}

impl Body<'_> {
    fn record_index(&self, ty: Ty) -> u32 {
        let Ty::Record(id) = ty else {
            unreachable!("expected struct")
        };
        self.ids.records[id].expect("live struct")
    }

    pub(super) fn spill(&mut self, ty: Ty) -> u32 {
        let slot = self.params + self.locals.len() as u32;
        self.locals.push(self.ids.value(ty));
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

    // Consume the old root, replace the selected field and rebuild its ancestors.
    pub(super) fn replace(
        &mut self,
        ty: Ty,
        path: &[usize],
        write: &mut impl FnMut(&mut Self) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let Some((&field, rest)) = path.split_first() else {
            return write(self);
        };
        let Ty::Record(id) = ty else {
            unreachable!("expected struct")
        };
        let old = self.spill(ty);
        for i in 0..self.records[id].fields.len() {
            self.emit(I::LocalGet(old));
            self.get_field(ty, i);
            if i == field {
                self.replace(self.records[id].fields[i].ty, rest, write)?;
            }
        }
        self.emit(I::StructNew(self.record_index(ty)));
        Ok(())
    }

    pub(super) fn copy_array(&mut self, ty: Ty) -> u32 {
        use super::vector::BUFFER;
        let old = self.spill(ty);
        let len = ty.array().count as i32;
        self.seq(&[I::I32Const(len), I::ArrayNewDefault(BUFFER)]);
        let new = self.spill(ty);
        self.seq(&[
            I::LocalGet(new),
            I::I32Const(0),
            I::LocalGet(old),
            I::I32Const(0),
            I::I32Const(len),
            I::ArrayCopy {
                array_type_index_dst: BUFFER,
                array_type_index_src: BUFFER,
            },
        ]);
        new
    }

    pub(super) fn update(
        &mut self,
        ty: Ty,
        path: &[usize],
        element: Option<&super::Element>,
        value: &Expr,
    ) -> Result<(), Diagnostic> {
        self.replace(ty, path, &mut |body| {
            if let Some(e) = element {
                let new = body.copy_array(e.container);
                body.emit(I::LocalGet(new));
                body.array_index(&e.index, e.pos, e.container.array())?;
                body.expr(value)?;
                body.seq(&[I::ArraySet(super::vector::BUFFER), I::LocalGet(new)]);
                Ok(())
            } else {
                body.emit(I::Drop);
                body.expr(value)
            }
        })
    }
}
