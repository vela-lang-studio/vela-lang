//! Rewrite references when relocating functions across modules.
use super::*;

impl Function {
    pub(crate) fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        for range in &mut self.modifies {
            range.start.call_targets(visit);
            range.end.call_targets(visit);
        }
        for clause in self
            .requires
            .iter_mut()
            .chain(&mut self.captures)
            .chain(&mut self.ensures)
        {
            clause.call_targets(visit);
        }
        self.body.call_targets(visit);
    }
}

impl Block {
    fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        if let Some(measure) = &mut self.decreases {
            measure.call_targets(visit);
        }
        for statement in &mut self.stmts {
            let expr = match statement {
                Stmt::Eval(e)
                | Stmt::Assert(e)
                | Stmt::Return(e)
                | Stmt::Let(_, e)
                | Stmt::Assign(_, e) => e,
                Stmt::Update(_, _, path, value) => {
                    if let Some(e) = &mut path.element {
                        e.index.call_targets(visit);
                    }
                    value
                }
                Stmt::If(test, yes, no) => {
                    yes.call_targets(visit);
                    no.call_targets(visit);
                    test
                }
                Stmt::While(test, clauses, body) => {
                    for clause in clauses {
                        clause.call_targets(visit);
                    }
                    body.call_targets(visit);
                    test
                }
            };
            expr.call_targets(visit);
        }
    }
}

impl Expr {
    fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        match &mut self.kind {
            Kind::Call(_, args) | Kind::Builtin(_, args) | Kind::Array(args) => {
                for arg in args {
                    arg.call_targets(visit);
                }
                if let Kind::Call(id, _) = &mut self.kind {
                    visit(id);
                }
            }
            Kind::Record(fields) => {
                for (_, field) in fields {
                    field.call_targets(visit);
                }
            }
            Kind::View(view) => {
                view.base.call_targets(visit);
                for arg in view.start.iter_mut().chain(&mut view.end) {
                    arg.call_targets(visit);
                }
            }
            Kind::Length(arg)
            | Kind::Field(arg, _)
            | Kind::Cast(arg)
            | Kind::Neg(arg)
            | Kind::Not(arg) => arg.call_targets(visit),
            Kind::Index(lhs, rhs) | Kind::Binary(_, lhs, rhs) => {
                lhs.call_targets(visit);
                rhs.call_targets(visit);
            }
            Kind::Int(_)
            | Kind::Bool(_)
            | Kind::Local(_)
            | Kind::Unit
            | Kind::Str(_)
            | Kind::Result
            | Kind::Borrow(_) => {}
        }
    }
}
