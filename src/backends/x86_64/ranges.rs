//! Inclusive i64 intervals for scalar locals. Missing facts keep all traps.
use super::{Builtin, Expr, Kind, Op, Stmt, Ty};

type Bounds = (i64, i64);

struct Guard {
    id: usize,
    bound: i64,
    ascending: bool,
}

impl Guard {
    fn from(test: &Expr) -> Option<Self> {
        let Kind::Binary(op @ (Op::Lt | Op::Gt), left, right) = &test.kind else {
            return None;
        };
        let Kind::Local(id) = left.kind else {
            return None;
        };
        if left.ty != Ty::I64 {
            return None;
        }
        let ascending = *op == Op::Lt;
        let limit = match right.kind {
            Kind::Int(n) => n,
            _ if ascending => i64::MAX,
            _ => i64::MIN,
        };
        let bound = if ascending {
            limit.checked_sub(1)?
        } else {
            limit.checked_add(1)?
        };
        Some(Self {
            id,
            bound,
            ascending,
        })
    }

    // On any successful back edge a monotone final step preserves the
    // opposite endpoint of the entry interval.
    fn monotone(&self, stmt: &Stmt) -> bool {
        let step = if self.ascending { Op::Add } else { Op::Sub };
        if let Stmt::Assign(id, value) = stmt
            && *id == self.id
            && let Kind::Binary(op, left, right) = &value.kind
        {
            *op == step
                && matches!(left.kind, Kind::Local(n) if n == self.id)
                && matches!(right.kind, Kind::Int(n) if n >= 0)
        } else {
            false
        }
    }
}

#[derive(Default)]
pub(super) struct Ranges {
    locals: Vec<Option<Bounds>>,
    loops: usize,
}

impl Ranges {
    pub fn clear(&mut self) {
        self.locals.clear();
    }

    fn set(&mut self, id: usize, bounds: Bounds) {
        if self.locals.len() <= id {
            self.locals.resize(id + 1, None);
        }
        self.locals[id] = Some(bounds);
    }

    pub fn bind(&mut self, id: usize, value: &Expr) {
        if let Some(bounds) = self.bounds(value, 0) {
            self.set(id, bounds);
        }
    }

    pub fn forget(&mut self, id: usize) {
        if let Some(slot) = self.locals.get_mut(id) {
            *slot = None;
        }
    }

    // The next iteration may start after any of these writes. Calls cannot
    // mutate scalar bindings. Mutable slices only reference aggregate storage.
    fn forget_writes(&mut self, statements: &[Stmt]) {
        for stmt in statements {
            match stmt {
                Stmt::Assign(id, _) => self.forget(*id),
                Stmt::While(_, _, body) => self.forget_writes(&body.stmts),
                Stmt::If(_, yes, no) => {
                    self.forget_writes(&yes.stmts);
                    self.forget_writes(&no.stmts);
                }
                Stmt::Let(..)
                | Stmt::Update(..)
                | Stmt::Eval(_)
                | Stmt::Assert(_)
                | Stmt::Return(_) => (),
            }
        }
    }

    pub fn enter(&mut self, condition: &Expr, body: &[Stmt]) -> Option<usize> {
        self.loops += 1;
        let guard = Guard::from(condition);
        let writes = match body.split_last() {
            Some((last, prefix)) if guard.as_ref().is_some_and(|g| g.monotone(last)) => prefix,
            _ => body,
        };
        self.forget_writes(writes);
        let Guard {
            id,
            bound,
            ascending,
        } = guard?;
        let (lo, hi) = self
            .locals
            .get(id)
            .copied()
            .flatten()
            .unwrap_or((i64::MIN, i64::MAX));
        let interval = if ascending {
            (lo.min(bound), bound)
        } else {
            (bound, hi.max(bound))
        };
        self.set(id, interval);
        Some(id)
    }

    pub fn exit(&mut self, guard: Option<usize>) {
        if let Some(id) = guard {
            self.forget(id);
        }
        self.loops -= 1;
    }

    pub fn safe(&self, value: &Expr) -> bool {
        // Limit reinspection when emitting nested expressions.
        self.loops > 0 && self.bounds(value, 2).is_some()
    }

    pub fn fits(&self, value: &Expr, target: Ty) -> bool {
        self.bounds(value, 0).is_some_and(|(lo, hi)| {
            i128::from(lo) >= target.min() && i128::from(hi) <= target.max()
        })
    }

    fn bounds(&self, value: &Expr, depth: u8) -> Option<Bounds> {
        if value.ty != Ty::I64 {
            return None;
        }
        match &value.kind {
            Kind::Local(id) => *self.locals.get(*id)?,
            Kind::Int(n) => Some((*n, *n)),
            Kind::Builtin(Builtin::Read, _) => Some((-1, 255)),
            // A nonnegative mask clears the sign bit and can only lose bits.
            // Its other operand still runs, including any checks of its own.
            Kind::Binary(Op::BitAnd, left, right) => match (&left.kind, &right.kind) {
                (Kind::Int(n), _) | (_, Kind::Int(n)) if *n >= 0 => Some((0, *n)),
                _ => None,
            },
            Kind::Binary(op, left, right) if depth > 0 => {
                let (a, b) = self.bounds(left, depth - 1)?;
                let (c, d) = self.bounds(right, depth - 1)?;
                match op {
                    Op::Add => Some((a.checked_add(c)?, b.checked_add(d)?)),
                    Op::Sub => Some((a.checked_sub(d)?, b.checked_sub(c)?)),
                    Op::Mul if a == b || c == d => {
                        let x = a.checked_mul(c)?;
                        let y = b.checked_mul(d)?;
                        Some((x.min(y), x.max(y)))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
