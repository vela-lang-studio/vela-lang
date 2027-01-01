use crate::{Diagnostic, ir::*};
use std::collections::HashSet;

pub fn check(function: &Function) -> Result<(), Diagnostic> {
    if function
        .locals
        .iter()
        .any(|local| local.ty == Ty::Vector || local.ty.is_borrow())
    {
        State {
            function,
            moved: HashSet::new(),
            loans: Vec::new(),
        }
        .block(&function.body)?;
    }
    Ok(())
}

struct State<'f> {
    function: &'f Function,
    moved: HashSet<usize>,
    loans: Vec<(usize, Ty)>,
}

impl State<'_> {
    fn block(&mut self, block: &Block) -> Result<(), Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Eval(expr) | Stmt::Assert(expr) | Stmt::Return(expr) => self.expr(expr)?,
                Stmt::Let(id, expr) | Stmt::Assign(id, expr) => {
                    self.expr(expr)?;
                    self.moved.remove(id);
                }
                Stmt::If(test, yes, no) => {
                    self.expr(test)?;
                    let incoming = self.moved.clone();
                    self.block(yes)?;
                    let yes_out = std::mem::replace(&mut self.moved, incoming);
                    self.block(no)?;
                    if no.returns {
                        self.moved = yes_out;
                    } else if !yes.returns {
                        self.moved.extend(yes_out);
                    }
                }
                Stmt::While(test, _, body) => {
                    // The first iteration and every back edge must agree on what is safe to use.
                    let mut head = self.moved.clone();
                    loop {
                        self.expr(test)?;
                        let exit = self.moved.clone();
                        self.block(body)?;
                        if body.returns || self.moved.is_subset(&head) {
                            self.moved = exit;
                            break;
                        }
                        head.extend(self.moved.drain());
                        self.moved.clone_from(&head);
                    }
                }
            }
        }
        for id in block.owned_vectors() {
            self.moved.remove(&id);
        }
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            Kind::Local(id) | Kind::Borrow(id) => {
                if self.moved.contains(id) {
                    return Err(Diagnostic::new(
                        expr.pos,
                        format!("use of moved vector '{}'", self.function.locals[*id].name),
                    ));
                }
                if self
                    .loans
                    .iter()
                    .any(|(root, ty)| root == id && (*ty != Ty::Shared || expr.ty != Ty::Shared))
                {
                    return Err(Diagnostic::new(
                        expr.pos,
                        format!("conflicting borrow of '{}'", self.function.locals[*id].name),
                    ));
                }
                if expr.ty == Ty::Vector {
                    self.moved.insert(*id);
                } else if expr.ty.is_borrow() {
                    self.loans.push((*id, expr.ty));
                }
            }
            Kind::Call(_, args) | Kind::Builtin(_, args) => {
                let base = self.loans.len();
                for arg in args {
                    self.expr(arg)?;
                }
                self.loans.truncate(base);
            }
            Kind::Neg(v) | Kind::Not(v) => self.expr(v)?,
            Kind::Binary(_, left, right) => {
                self.expr(left)?;
                self.expr(right)?;
            }
            Kind::Int(_) | Kind::Bool(_) | Kind::Str(_) | Kind::Unit | Kind::Result => {}
        }
        Ok(())
    }
}
