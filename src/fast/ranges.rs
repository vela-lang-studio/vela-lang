//! Facts about signed scalar locals while emitting the current block.
use super::{Expr, Kind, Op, Ty};

#[derive(Default)]
pub(super) struct Ranges {
    upper: Option<(usize, i64)>,
}

impl Ranges {
    pub fn enter(&mut self, condition: &Expr) {
        self.upper = None;
        if let Kind::Binary(Op::Lt, left, right) = &condition.kind
            && left.ty == Ty::I64
            && let Kind::Local(id) = left.kind
        {
            let max = match right.kind {
                Kind::Int(n) => n,
                _ => i64::MAX,
            };
            self.upper = max.checked_sub(1).map(|n| (id, n));
        }
    }

    pub fn forget(&mut self, id: usize) {
        if self.upper.is_some_and(|(slot, _)| slot == id) {
            self.upper = None;
        }
    }

    pub fn safe(&self, value: &Expr) -> bool {
        if let Some((id, bound)) = self.upper
            && let Kind::Binary(Op::Add, left, right) = &value.kind
            && matches!(left.kind, Kind::Local(n) if n == id)
            && let Kind::Int(step) = right.kind
        {
            step >= 0 && bound.checked_add(step).is_some()
        } else {
            false
        }
    }
}
