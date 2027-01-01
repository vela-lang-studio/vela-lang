use super::{Proof, State};
use crate::ir::{Expr, Ty};

pub(super) fn literal(ty: Ty, value: i64) -> String {
    let word = (value as u64) & (u64::MAX >> (64 - ty.bits()));
    format!("#x{word:0width$x}", width = ty.bits() as usize / 4)
}

pub(super) fn extend(ty: Ty, value: &str, width: u32) -> String {
    let kind = if ty.signed() {
        "sign_extend"
    } else {
        "zero_extend"
    };
    format!("((_ {kind} {}) {value})", width - ty.bits())
}

impl Proof<'_> {
    pub(super) fn cast(
        &mut self,
        state: &mut State,
        expr: &Expr,
        from: Ty,
        value: String,
    ) -> String {
        let to = expr.ty;
        let converted = match to.bits().cmp(&from.bits()) {
            std::cmp::Ordering::Equal => value.clone(),
            std::cmp::Ordering::Less => {
                self.bind(to, format!("((_ extract {} 0) {value})", to.bits() - 1))
            }
            std::cmp::Ordering::Greater => self.bind(to, extend(from, &value, to.bits())),
        };
        if to.min() > from.min() || to.max() < from.max() {
            // One extra bit distinguishes negative values from every unsigned source.
            let before = extend(from, &value, 65);
            let after = extend(to, &converted, 65);
            self.arithmetic(
                state,
                expr.pos,
                "integer overflow",
                &format!("(= {before} {after})"),
            );
        }
        converted
    }
}
