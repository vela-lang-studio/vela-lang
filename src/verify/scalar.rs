use super::{Proof, State};
use crate::ir::{Expr, Op, Ty};

pub(super) fn literal(ty: Ty, value: i64) -> String {
    let word = (value as u64) & (u64::MAX >> (64 - ty.bits()));
    format!("#x{word:0width$x}", width = ty.bits() as usize / 4)
}

fn extend(ty: Ty, value: &str, width: u32) -> String {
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

    pub(super) fn negate(&mut self, state: &mut State, expr: &Expr, a: &str) -> String {
        let min = literal(expr.ty, expr.ty.min() as i64);
        let compare = if expr.ty.signed() { "distinct" } else { "=" };
        self.arithmetic(
            state,
            expr.pos,
            "integer overflow",
            &format!("({compare} {a} {min})"),
        );

        self.bind(expr.ty, format!("(bvneg {a})"))
    }

    pub(super) fn binary(
        &mut self,
        state: &mut State,
        expr: &Expr,
        op: Op,
        ty: Ty,
        a: &str,
        b: &str,
    ) -> String {
        use Op::*;
        let operation = match op {
            Add => "bvadd",
            Sub => "bvsub",
            Mul => "bvmul",
            Div if ty.signed() => "bvsdiv",
            Rem if ty.signed() => "bvsrem",
            Div => "bvudiv",
            Rem => "bvurem",
            BitAnd => "bvand",
            BitOr => "bvor",
            BitXor => "bvxor",
            Shl => "bvshl",
            Shr if ty.signed() => "bvashr",
            Shr => "bvlshr",
            Lt if ty.signed() => "bvslt",
            Gt if ty.signed() => "bvsgt",
            Le if ty.signed() => "bvsle",
            Ge if ty.signed() => "bvsge",
            Lt => "bvult",
            Gt => "bvugt",
            Le => "bvule",
            Ge => "bvuge",
            Eq => "=",
            Ne => "distinct",
            And => "and",
            Or => "or",
        };
        let count;
        let rhs = if matches!(op, Shl | Shr) && ty.bits() < 64 {
            count = format!("((_ extract {} 0) {b})", ty.bits() - 1);
            &count
        } else {
            b
        };
        // The zero and overflow obligations below apply even to equal operands.
        let value = if matches!(op, Div | Rem) && a == b {
            literal(ty, i64::from(op == Div))
        } else {
            self.bind(expr.ty, format!("({operation} {a} {rhs})"))
        };
        match op {
            Add | Sub | Mul => {
                let extra = if op == Mul { ty.bits() } else { 1 };
                let wide = |v: &str| extend(ty, v, ty.bits() + extra);
                let fits = format!("(= {} ({operation} {} {}))", wide(&value), wide(a), wide(b));
                self.arithmetic(state, expr.pos, "integer overflow", &fits);
            }
            Shl | Shr => self.arithmetic(
                state,
                expr.pos,
                "shift count out of range",
                &format!("(bvult {b} #x{:016x})", ty.bits()),
            ),
            Div | Rem => {
                let zero = literal(ty, 0);
                self.arithmetic(
                    state,
                    expr.pos,
                    "division by zero",
                    &format!("(distinct {b} {zero})"),
                );
                if ty.signed() {
                    let min = literal(ty, ty.min() as i64);
                    let negative_one = literal(ty, -1);
                    self.arithmetic(
                        state,
                        expr.pos,
                        "integer overflow",
                        &format!("(not (and (= {a} {min}) (= {b} {negative_one})))"),
                    );
                }
            }
            _ => {}
        }

        value
    }
}
