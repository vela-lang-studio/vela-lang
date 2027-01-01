//! Wasm GC records are immutable. Copies can share a reference until an update.
use super::{Body, Expr, I, Record, Ty, module::value_type, wasm};
use crate::Diagnostic;

pub(super) fn declare(
    types: &mut wasm::TypeSection,
    records: &[Record],
    mut live: Vec<bool>,
) -> Result<Vec<Option<u32>>, Diagnostic> {
    // By-value fields always refer to earlier declarations.
    for (id, record) in records.iter().enumerate().rev() {
        if live[id] {
            for field in &record.fields {
                if let Ty::Record(nested) = field.ty {
                    live[nested] = true;
                }
            }
        }
    }
    let mut ids = vec![None; records.len()];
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
        ids[id] = Some(types.len());
        types
            .ty()
            .struct_(record.fields.iter().map(|field| wasm::FieldType {
                element_type: wasm::StorageType::Val(value_type(field.ty, &ids)),
                mutable: false,
            }));
    }
    Ok(ids)
}

impl Body<'_> {
    fn record_index(&self, ty: Ty) -> u32 {
        let Ty::Record(id) = ty else {
            unreachable!("expected struct")
        };
        self.record_ids[id].expect("live struct")
    }

    fn spill(&mut self, ty: Ty) -> u32 {
        let slot = self.params + self.locals.len() as u32;
        self.locals.push(value_type(ty, self.record_ids));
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
        ty: Ty,
        path: &[usize],
        element: Option<&super::Element>,
        value: &Expr,
    ) -> Result<(), Diagnostic> {
        let old = self.spill(ty);
        if path.is_empty() {
            use super::vector::BUFFER;
            let e = element.expect("element update");
            let len = e.array.count as i32;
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
                I::LocalGet(new),
            ]);
            self.array_index(&e.index, e.pos, e.array)?;
            self.expr(value)?;
            self.seq(&[I::ArraySet(BUFFER), I::LocalGet(new)]);
            return Ok(());
        }
        let Ty::Record(id) = ty else {
            unreachable!("expected struct")
        };
        for i in 0..self.records[id].fields.len() {
            if i == path[0] && path.len() == 1 && element.is_none() {
                self.expr(value)?;
                continue;
            }
            self.emit(I::LocalGet(old));
            self.get_field(ty, i);
            if i == path[0] {
                self.update(self.records[id].fields[i].ty, &path[1..], element, value)?;
            }
        }
        self.emit(I::StructNew(self.record_index(ty)));
        Ok(())
    }
}
