//! Inline elements use the same low-address, low-bit layout as integer fields.
use super::{Array, Diagnostic, Expr, Proof, State, Ty, scalar::literal};

enum Location {
    Offset(u32),
    Shift(String),
}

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

    fn location(
        &mut self,
        state: &mut State,
        a: Array,
        pos: usize,
        index: &Expr,
    ) -> Result<Location, Diagnostic> {
        let i = self.expr(state, index)?;
        let len = literal(Ty::I64, i64::from(a.count));
        self.index(state, pos, "array index out of bounds", &i, &len);
        if let super::Kind::Int(n) = index.kind
            && (0..i64::from(a.count)).contains(&n)
        {
            return Ok(Location::Offset(n as u32 * a.align()));
        }
        Ok(Location::Shift(Self::element_shift(a, &i)))
    }

    fn element_shift(a: Array, i: &str) -> String {
        let offset = format!(
            "(bvmul {i} {})",
            literal(Ty::I64, i64::from(a.element().bits()))
        );
        // Bounds are checked at full width before adapting the bit offset.
        let width = a.size() * 8;
        match width.cmp(&64) {
            std::cmp::Ordering::Less => format!("((_ extract {} 0) {offset})", width - 1),
            std::cmp::Ordering::Equal => offset,
            std::cmp::Ordering::Greater => format!("((_ zero_extend {}) {offset})", width - 64),
        }
    }

    pub(super) fn view(
        &mut self,
        state: &mut State,
        view: &super::View,
        pos: usize,
    ) -> Result<String, Diagnostic> {
        let data = self.expr(state, &view.base)?;
        let len = match view.base.ty {
            Ty::Array(a) => literal(Ty::I64, i64::from(a.count)),
            _ => super::sequence::length(&data, view.base.ty),
        };
        let begin = if let Some(lo) = &view.start {
            self.expr(state, lo)?
        } else {
            literal(Ty::I64, 0)
        };
        let end = if let Some(hi) = &view.end {
            self.expr(state, hi)?
        } else {
            len.clone()
        };
        if view.start.is_some() || view.end.is_some() {
            self.arithmetic(
                state,
                pos,
                "slice out of bounds",
                &format!("(and (bvule {begin} {end}) (bvule {end} {len}))"),
            );
        }
        let index = format!("(bvadd {begin} i)");
        let read = if let Ty::Array(a) = view.base.ty {
            let shift = Self::element_shift(a, &index);
            let last = a.element().bits() - 1;
            format!("((_ extract {last} 0) (bvlshr {data} {shift}))")
        } else {
            format!("({data} {index})")
        };
        Ok(self.sequence(&format!("(bvsub {end} {begin})"), view.item(), read))
    }

    pub(super) fn array_set(
        &mut self,
        state: &mut State,
        data: String,
        e: &super::Element,
        value: &Expr,
    ) -> Result<String, Diagnostic> {
        let location = self.location(state, e.container.array(), e.pos, &e.index)?;
        let value = self.expr(state, value)?;
        let shift = match location {
            Location::Offset(offset) => {
                return Ok(super::records::replace(
                    e.container.array().size(),
                    offset,
                    e.container.array().align(),
                    data,
                    value,
                ));
            }
            Location::Shift(shift) => shift,
        };
        let bits = e.container.array().element().bits();
        let pad = e.container.array().size() * 8 - bits;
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
        let term = match self.location(state, a, pos, index)? {
            Location::Offset(offset) => super::records::extract(&data, offset, a.align()),
            Location::Shift(shift) => {
                let last = a.element().bits() - 1;
                format!("((_ extract {last} 0) (bvlshr {data} {shift}))")
            }
        };
        Ok(self.bind(a.element(), term))
    }
}
