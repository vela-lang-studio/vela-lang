use crate::{Diagnostic, ir::*};
use std::collections::{HashMap, HashSet};

pub fn check(function: &Function) -> Result<(), Diagnostic> {
    if function
        .locals
        .iter()
        .any(|local| local.ty == Ty::Vector || local.ty.is_borrow())
    {
        let mut state = State {
            function,
            path: Path::default(),
            loop_inputs: None,
            loans: Vec::new(),
        };
        for spec in function
            .requires
            .iter()
            .chain(function.modifies.iter().flat_map(|r| [&r.start, &r.end]))
            .chain(&function.captures)
            .chain(&function.ensures)
            .chain(function.body.decreases.as_deref())
        {
            state.expr(spec)?;
        }
        state.block(&function.body)?;
    }
    Ok(())
}

#[derive(Default, Clone)]
struct Path {
    moved: HashSet<usize>,
    written: HashSet<usize>,
}

struct State<'f> {
    function: &'f Function,
    path: Path,
    loop_inputs: Option<HashMap<usize, usize>>,
    loans: Vec<(usize, Ty)>,
}

impl State<'_> {
    fn block(&mut self, block: &Block) -> Result<(), Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Eval(expr) | Stmt::Assert(expr) | Stmt::Return(expr) => self.expr(expr)?,
                Stmt::Let(id, expr) | Stmt::Assign(id, expr) => {
                    self.expr(expr)?;
                    self.path.moved.remove(id);
                    if expr.ty == Ty::Vector && self.loop_inputs.is_some() {
                        self.path.written.insert(*id);
                    }
                }
                Stmt::Update(_, _, path, value) => {
                    if let Some(e) = &path.element {
                        self.expr(&e.index)?;
                    }
                    self.expr(value)?;
                }
                Stmt::If(test, yes, no) => {
                    self.expr(test)?;
                    let incoming = self.path.clone();
                    self.block(yes)?;
                    let yes_out = std::mem::replace(&mut self.path, incoming);
                    self.block(no)?;
                    if no.returns {
                        self.path = yes_out;
                    } else if !yes.returns {
                        self.path.moved.extend(yes_out.moved);
                        self.path.written.retain(|id| yes_out.written.contains(id));
                    }
                }
                Stmt::While(test, invariants, body) => self.loop_body(test, invariants, body)?,
            }
        }
        for id in block.owned_vectors() {
            self.path.moved.remove(&id);
            self.path.written.remove(&id);
        }
        Ok(())
    }

    fn record_use(&mut self, id: usize, pos: usize) {
        if let Some(inputs) = &mut self.loop_inputs
            && !self.path.written.contains(&id)
        {
            inputs.entry(id).or_insert(pos);
        }
    }

    fn loop_body(
        &mut self,
        test: &Expr,
        invariants: &[Expr],
        body: &Block,
    ) -> Result<(), Diagnostic> {
        // A vector used before a definite write must still be available on every back edge.
        let outer = self.loop_inputs.replace(HashMap::new());
        let outer_writes = std::mem::take(&mut self.path.written);
        for spec in invariants.iter().chain(body.decreases.as_deref()) {
            self.expr(spec)?;
        }
        self.expr(test)?;
        let exit = self.path.moved.clone();
        self.block(body)?;
        let inputs = std::mem::replace(&mut self.loop_inputs, outer).unwrap();
        self.path.written = outer_writes;
        if !body.returns {
            if let Some((&id, &pos)) = inputs
                .iter()
                .filter(|(id, _)| self.path.moved.contains(id))
                .min_by_key(|(_, pos)| *pos)
            {
                return Err(Diagnostic::new(
                    pos,
                    format!(
                        "vector '{}' may be moved on a previous iteration",
                        self.function.locals[id].name
                    ),
                ));
            }
            self.path.moved.extend(exit);
        } else {
            self.path.moved = exit;
        }
        for (id, pos) in inputs {
            self.record_use(id, pos);
        }
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            Kind::Local(id) | Kind::Borrow(id) => {
                if self.path.moved.contains(id) {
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
                if self.function.locals[*id].ty == Ty::Vector {
                    self.record_use(*id, expr.pos);
                }
                if expr.ty == Ty::Vector {
                    self.path.moved.insert(*id);
                } else if expr.ty.is_vector_borrow() {
                    self.loans.push((*id, expr.ty));
                }
            }
            Kind::Call(_, args) | Kind::Builtin(_, args) | Kind::Array(args) => {
                let base = self.loans.len();
                for arg in args {
                    self.expr(arg)?;
                }
                self.loans.truncate(base);
            }
            Kind::Record(fields) => {
                for (_, field) in fields {
                    self.expr(field)?;
                }
            }
            Kind::View(view) => {
                for operand in view.operands() {
                    self.expr(operand)?;
                }
            }
            Kind::Length(v) | Kind::Field(v, _) | Kind::Cast(v) | Kind::Neg(v) | Kind::Not(v) => {
                self.expr(v)?
            }
            Kind::Index(left, right) | Kind::Binary(_, left, right) => {
                self.expr(left)?;
                self.expr(right)?;
            }
            Kind::Int(_) | Kind::Bool(_) | Kind::Str(_) | Kind::Unit | Kind::Result => {}
        }
        Ok(())
    }
}
