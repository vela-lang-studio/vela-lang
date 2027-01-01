//! Inline elements use the same low-address, low-bit layout as integer fields.
use super::{Array, Diagnostic, Expr, Proof, State, Ty, scalar::literal};

impl Proof<'_> {
    pub(super) fn array(
        &mut self,
        state: &mut State,
        ty: Ty,
        elements: &[Expr],
    ) -> Result<String, Diagnostic> {
        let mut parts = elements
            .iter()
            .map(|v| self.expr(state, v))
            .collect::<Result<Vec<_>, _>>()?;
        let term = if parts.len() == 1 {
            format!("((_ repeat {}) {})", ty.array().count, parts[0])
        } else {
            let mut packed = parts.pop().unwrap();
            while let Some(lower) = parts.pop() {
                packed = format!("(concat {packed} {lower})");
            }
            packed
        };
        Ok(self.bind(ty, term))
    }

    fn shift(
        &mut self,
        state: &mut State,
        a: Array,
        pos: usize,
        index: &Expr,
    ) -> Result<String, Diagnostic> {
        let i = self.expr(state, index)?;
        let len = literal(Ty::I64, i64::from(a.count));
        self.index(state, pos, "array index out of bounds", &i, &len);
        let offset = format!(
            "(bvmul {i} {})",
            literal(Ty::I64, i64::from(a.element().bits()))
        );
        // Bounds are checked at full width before adapting the bit offset.
        let width = a.size() * 8;
        Ok(match width.cmp(&64) {
            std::cmp::Ordering::Less => format!("((_ extract {} 0) {offset})", width - 1),
            std::cmp::Ordering::Equal => offset,
            std::cmp::Ordering::Greater => format!("((_ zero_extend {}) {offset})", width - 64),
        })
    }

    pub(super) fn array_set(
        &mut self,
        state: &mut State,
        data: String,
        e: &super::Element,
        value: &Expr,
    ) -> Result<String, Diagnostic> {
        let shift = self.shift(state, e.array, e.pos, &e.index)?;
        let value = self.expr(state, value)?;
        let bits = e.array.element().bits();
        let pad = e.array.size() * 8 - bits;
        let mask = format!("((_ zero_extend {pad}) (bvnot (_ bv0 {bits})))");
        let part = format!("((_ zero_extend {pad}) {value})");
        Ok(format!(
            "(bvor (bvand {data} (bvnot (bvshl {mask} {shift}))) (bvshl {part} {shift}))"
        ))
    }

    pub(super) fn array_get(
        &mut self,
        state: &mut State,
        base: &Expr,
        index: &Expr,
        pos: usize,
    ) -> Result<String, Diagnostic> {
        let data = self.expr(state, base)?;
        let a = base.ty.array();
        let shift = self.shift(state, a, pos, index)?;
        let last = a.element().bits() - 1;
        Ok(self.bind(
            a.element(),
            format!("((_ extract {last} 0) (bvlshr {data} {shift}))"),
        ))
    }
}
