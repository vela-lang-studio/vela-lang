//! Inline elements use the same low-address, low-bit layout as integer fields.
use super::{Array, Diagnostic, Expr, Kind, Proof, State, Ty, View, records, scalar::literal};

/// Index into a logical sequence or into part of a packed value.
pub(super) struct Source {
    pub start: String,
    pub packed: Option<Packed>,
}

pub(super) struct Packed {
    root: Ty,
    offset: u32,
    array: Array,
}

// Recognize only literals. The full-width check still precedes every projection.
fn fixed_window(view: &View, a: Array) -> Option<std::ops::Range<i64>> {
    let constant = |bound: &Option<Expr>, default| match bound {
        None => Some(default),
        Some(Expr {
            kind: Kind::Int(n), ..
        }) => Some(*n),
        Some(_) => None,
    };
    let lo = constant(&view.start, 0)?;
    let hi = constant(&view.end, i64::from(a.count))?;
    Some(lo..hi)
}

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
        view: &View,
        pos: usize,
    ) -> Result<(String, Option<Source>), Diagnostic> {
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
        let length = format!("(bvsub {end} {begin})");
        if let Some(limit) = view.limit() {
            let max = literal(Ty::I64, limit);
            self.arithmetic(
                state,
                pos,
                "slice out of bounds",
                &format!("(bvule {length} {max})"),
            );
        }
        let mut source = Source {
            start: begin,
            packed: None,
        };
        let read = if let Ty::Array(a) = view.base.ty {
            let (mut offset, array) = if let Some(window) = fixed_window(view, a) {
                if window.is_empty() || window.start < 0 || window.end > i64::from(a.count) {
                    // An empty slice has no accessible bits. Invalid bounds already
                    // fail the preceding obligation on every reachable path.
                    let item = a.element();
                    return Ok((self.sequence(&length, item, literal(item, 0)), None));
                }
                source.start = literal(Ty::I64, 0);
                let count = (window.end - window.start) as u32;
                (window.start as u32 * a.align(), Array { count, ..a })
            } else {
                (0, a)
            };
            let data = records::extract(&data, offset, array.size());
            // Write-back addresses the root, while the read addresses the selected field.
            let (_, root, fields) = view.place();
            let mut container = root;
            for index in fields {
                let field = &self.program.record(container).fields[index];
                offset += field.offset;
                container = field.ty;
            }
            source.packed = Some(Packed {
                root,
                offset,
                array,
            });
            Self::read_at(array, &data, &source.start)
        } else {
            format!("({data} (bvadd {} i))", source.start)
        };
        Ok((self.sequence(&length, view.item(), read), Some(source)))
    }

    pub(super) fn array_set(
        &mut self,
        state: &mut State,
        data: String,
        e: &super::Element,
        value: &Expr,
    ) -> Result<String, Diagnostic> {
        let a = e.container.array();
        let location = self.location(state, a, e.pos, &e.index)?;
        let value = self.expr(state, value)?;
        let shift = match location {
            Location::Offset(offset) => {
                return Ok(super::records::replace(
                    a.size(),
                    offset,
                    a.align(),
                    data,
                    value,
                ));
            }
            Location::Shift(shift) => shift,
        };
        let bits = a.element().bits();
        let pad = a.size() * 8 - bits;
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
            Location::Shift(shift) => Self::shifted(a, &data, &shift),
        };
        Ok(self.bind(a.element(), term))
    }

    fn shifted(a: Array, data: &str, shift: &str) -> String {
        let last = a.element().bits() - 1;
        format!("((_ extract {last} 0) (bvlshr {data} {shift}))")
    }

    fn read_at(a: Array, data: &str, start: &str) -> String {
        Self::shifted(
            a,
            data,
            &Self::element_shift(a, &format!("(bvadd {start} i)")),
        )
    }

    // Caller and callee must observe the same fresh bits, including when
    // postconditions relate a changed byte to its value on entry.
    pub(super) fn write_packed(
        &mut self,
        packed: Packed,
        original: String,
        start: &str,
        lo: &str,
        hi: &str,
    ) -> (String, String) {
        let Packed {
            root,
            offset,
            array,
        } = packed;
        let old = records::extract(&original, offset, array.size());
        let new = self.changed_region(array, &old, lo, hi);
        let read = Self::read_at(array, &new, start);
        let size = match root {
            Ty::Record(id) => self.program.records[id].size,
            Ty::Array(a) => a.size(),
            _ => unreachable!("packed owner"),
        };
        let value = records::replace(size, offset, array.size(), original, new);
        (self.bind(root, value), read)
    }

    // Mask the only interval a callee can change. The postcondition will
    // observe this same array, without introducing a constraint per element.
    fn changed_region(&mut self, a: Array, data: &str, start: &str, end: &str) -> String {
        let width = a.size() * 8;
        let after = |index: &str| {
            let shift = Self::element_shift(a, index);
            format!("(bvshl (bvnot (_ bv0 {width})) {shift})")
        };
        let ty = Ty::Array(a);
        let mask = self.bind(ty, format!("(bvxor {} {})", after(start), after(end)));
        let unknown = self.fresh(ty);
        self.bind(
            ty,
            format!("(bvor (bvand {unknown} {mask}) (bvand {data} (bvnot {mask})))"),
        )
    }

    pub(super) fn slice_set(
        &mut self,
        state: &mut State,
        slot: usize,
        e: &super::Element,
        value: &Expr,
    ) -> Result<(), Diagnostic> {
        let index = self.expr(state, &e.index)?;
        let data = state.locals[slot].clone();
        let len = super::sequence::length(&data, e.container);
        self.index(state, e.pos, "array index out of bounds", &index, &len);
        self.check_write(state, slot, e.pos, Some(&index));
        let result = self.expr(state, value)?;
        state.locals[slot] = self.sequence(
            &len,
            value.ty,
            format!("(ite (= i {index}) {result} ({data} i))"),
        );
        Ok(())
    }
}
