//! Spill slots are typed and live only until their expression or statement finishes.
use super::{Body, I, Ty, ValType};
use std::collections::HashMap;

pub(super) struct Locals {
    params: u32,
    pub(super) types: Vec<ValType>,
    active: Vec<(ValType, u32)>,
    free: HashMap<ValType, Vec<u32>>,
}

impl Locals {
    pub(super) fn new(params: usize, types: Vec<ValType>) -> Self {
        Self {
            params: params as u32,
            types,
            active: Vec::new(),
            free: HashMap::new(),
        }
    }

    pub(super) fn mark(&self) -> usize {
        self.active.len()
    }

    pub(super) fn release(&mut self, mark: usize) {
        for (ty, slot) in self.active.drain(mark..) {
            self.free.entry(ty).or_default().push(slot);
        }
    }

    fn acquire(&mut self, ty: ValType) -> u32 {
        let slot = self
            .free
            .get_mut(&ty)
            .and_then(Vec::pop)
            .unwrap_or_else(|| {
                let slot = self.params + self.types.len() as u32;
                self.types.push(ty);
                slot
            });
        self.active.push((ty, slot));
        slot
    }
}

impl Body<'_> {
    pub(super) fn spill(&mut self, ty: Ty) -> u32 {
        let slot = self.locals.acquire(self.ids.value(ty));
        self.emit(I::LocalSet(slot));
        slot
    }
}
