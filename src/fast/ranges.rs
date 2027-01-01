//! Inclusive i64 intervals for scalar locals. Missing facts keep all traps.
use super::{Builtin, Expr, Kind, Op, Stmt, Ty};

type Bounds = (i64, i64);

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
        let guard = match &condition.kind {
            Kind::Binary(Op::Lt, left, right) if left.ty == Ty::I64 => match left.kind {
                Kind::Local(id) => {
                    let limit = match right.kind {
                        Kind::Int(n) => n,
                        _ => i64::MAX,
                    };
                    limit.checked_sub(1).map(|upper| (id, upper))
                }
                _ => None,
            },
            _ => None,
        };
        // A final nonnegative increment preserves the initial lower bound
        // on every successful back edge. Other writes invalidate that bound.
        let writes = match body.split_last() {
            Some((Stmt::Assign(id, value), prefix))
                if guard.is_some_and(|(slot, _)| slot == *id)
                    && let Kind::Binary(Op::Add, left, right) = &value.kind
                    && matches!(left.kind, Kind::Local(n) if n == *id)
                    && matches!(right.kind, Kind::Int(n) if n >= 0) =>
            {
                prefix
            }
            _ => body,
        };
        self.forget_writes(writes);
        let (id, upper) = guard?;
        let lower = self
            .locals
            .get(id)
            .copied()
            .flatten()
            .map_or(i64::MIN, |(lo, _)| lo);
        self.set(id, (lower.min(upper), upper));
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

    fn bounds(&self, value: &Expr, depth: u8) -> Option<Bounds> {
        if value.ty != Ty::I64 {
            return None;
        }
        match &value.kind {
            Kind::Local(id) => *self.locals.get(*id)?,
            Kind::Int(n) => Some((*n, *n)),
            Kind::Builtin(Builtin::Read, _) => Some((-1, 255)),
            Kind::Binary(op, left, right) if depth > 0 => {
                let (a, b) = self.bounds(left, depth - 1)?;
                let (c, d) = self.bounds(right, depth - 1)?;
                match op {
                    Op::Add => Some((a.checked_add(c)?, b.checked_add(d)?)),
                    Op::Sub => Some((a.checked_sub(d)?, b.checked_sub(c)?)),
                    Op::Mul if c == d => {
                        let x = a.checked_mul(c)?;
                        let y = b.checked_mul(c)?;
                        Some((x.min(y), x.max(y)))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
