//! Symbolic verification over the same typed blocks as the interpreter.
mod calls;
mod integer;
mod solver;
use crate::{Diagnostic, Program, ir::*};
use std::fmt::Write;

#[derive(Debug)]
pub struct Verification {
    pub obligations: usize,
    pub smt2: String,
}

struct Goal<'a> {
    function: &'a Function,
    callee: Option<&'a str>,
    pos: usize,
    label: &'static str,
    expected: &'static str,
    end: usize,
}

#[derive(Clone)]
struct State {
    assume_defined: bool,
    path: String,
    locals: Vec<String>,
    result: String,
}

struct Proof<'a> {
    program: &'a Program,
    total: bool,
    entry_measure: Option<String>,
    current: usize,
    next: usize,
    component: Vec<usize>,
    script: String,
    goals: Vec<Goal<'a>>,
}

impl Program {
    /// Prove scalar safety and partial correctness without requiring termination.
    pub fn verify(&self) -> Result<Verification, Diagnostic> {
        self.verify_scalar(false)
    }

    /// Also prove termination under the scalar IR semantics, assuming sufficient resources.
    pub fn verify_total(&self) -> Result<Verification, Diagnostic> {
        self.verify_scalar(true)
    }

    fn verify_scalar(&self, total: bool) -> Result<Verification, Diagnostic> {
        if let Some(import) = self.first_c_import() {
            return Err(Diagnostic::new(
                import.pos,
                "unsupported C import in verification",
            ));
        }
        for function in &self.functions {
            let types = function
                .locals
                .iter()
                .map(|local| local.ty)
                .chain([function.ret]);
            for ty in types {
                if !ty.is_integer() && !matches!(ty, Ty::Bool | Ty::Unit) {
                    return Err(Diagnostic::new(
                        function.pos,
                        format!(
                            "unsupported type '{}' in scalar verification of '{}'",
                            ty.name(),
                            function.name
                        ),
                    ));
                }
            }
        }
        let mut proof = Proof {
            program: self,
            total,
            entry_measure: None,
            current: 0,
            next: 0,
            component: calls::components(&self.functions, total)?,
            script: "(set-logic QF_BV)\n(set-option :produce-models true)\n".into(),
            goals: vec![],
        };
        if total {
            proof.script.push_str("; total correctness of scalar IR\n");
        }
        for (i, f) in self.functions.iter().enumerate() {
            proof.current = i;
            proof.function(f)?;
        }
        proof.check()
    }
}

fn sort(ty: Ty) -> &'static str {
    match ty {
        Ty::Bool => "Bool",
        Ty::I8 | Ty::U8 => "(_ BitVec 8)",
        Ty::I16 | Ty::U16 => "(_ BitVec 16)",
        Ty::I32 | Ty::U32 => "(_ BitVec 32)",
        Ty::I64 | Ty::U64 => "(_ BitVec 64)",
        _ => {
            unreachable!("expected a scalar proof term")
        }
    }
}

impl<'a> Proof<'a> {
    fn name(&mut self) -> String {
        self.next += 1;
        format!("v{}", self.next)
    }

    fn fresh(&mut self, ty: Ty) -> String {
        if ty == Ty::Unit {
            return String::new();
        }
        let name = self.name();
        writeln!(self.script, "(declare-const {name} {})", sort(ty)).unwrap();
        name
    }

    fn bind(&mut self, ty: Ty, term: String) -> String {
        let name = self.name();
        writeln!(self.script, "(define-fun {name} () {} {term})", sort(ty)).unwrap();
        name
    }

    fn assume(&mut self, state: &mut State, term: &str) {
        state.path = self.bind(Ty::Bool, format!("(and {} {term})", state.path));
    }

    fn function(&mut self, f: &'a Function) -> Result<(), Diagnostic> {
        writeln!(self.script, "(push 1)\n; {}", f.name).unwrap();
        for (i, param) in f.locals[..f.params].iter().enumerate() {
            writeln!(self.script, "(declare-const p{i} {})", sort(param.ty)).unwrap();
        }
        let mut state = State {
            assume_defined: false,
            path: "true".into(),
            locals: (0..f.params).map(|i| format!("p{i}")).collect(),
            result: String::new(),
        };
        state.locals.resize(f.locals.len(), String::new());
        for cond in &f.requires {
            let pre = self.expr(&mut state, cond)?;
            if self.program.main == Some(self.current) {
                self.prove(&state, cond.pos, "main precondition", &pre);
            }
            self.assume(&mut state, &pre);
        }
        self.query(f.pos, "inconsistent preconditions", "sat", &state.path);
        self.entry_measure = if self.total
            && let Some(measure) = &f.body.decreases
        {
            Some(self.measure(&mut state, measure)?)
        } else {
            None
        };
        if !f.ensures.is_empty() {
            // Specifications must be safe for an arbitrary result, even if the body diverges.
            let mut spec = state.clone();
            spec.result = self.fresh(f.ret);
            for cond in &f.ensures {
                let post = self.expr(&mut spec, cond)?;
                self.assume(&mut spec, &post);
            }
        }
        self.block(&mut state, &f.body)?;
        self.script.push_str("(pop 1)\n");
        Ok(())
    }

    fn block(&mut self, state: &mut State, block: &Block) -> Result<(), Diagnostic> {
        let f = &self.program.functions[self.current];
        for stmt in &block.stmts {
            match stmt {
                Stmt::Eval(expr) => {
                    self.expr(state, expr)?;
                }
                Stmt::Let(i, expr) | Stmt::Assign(i, expr) => {
                    state.locals[*i] = self.expr(state, expr)?;
                }
                Stmt::Assert(cond) => {
                    let check = self.expr(state, cond)?;
                    self.prove(state, cond.pos, "assertion", &check);
                    self.assume(state, &check);
                }
                Stmt::Return(expr) => {
                    state.result = self.expr(state, expr)?;
                    for cond in &f.ensures {
                        let post = self.expr(state, cond)?;
                        self.prove(state, cond.pos, "postcondition", &post);
                        self.assume(state, &post);
                    }
                    state.path = "false".into();
                }
                Stmt::If(test, yes, no) => {
                    let cond = self.expr(state, test)?;
                    let mut a = state.clone();
                    self.assume(&mut a, &cond);
                    self.block(&mut a, yes)?;
                    self.assume(state, &format!("(not {cond})"));
                    self.block(state, no)?;
                    for (id, b) in state.locals.iter_mut().enumerate() {
                        let x = &a.locals[id];
                        if !x.is_empty() && !b.is_empty() && x != b {
                            *b = self.bind(f.locals[id].ty, format!("(ite {cond} {x} {b})"));
                        }
                    }
                    state.path = self.bind(Ty::Bool, format!("(or {} {})", a.path, state.path));
                }
                Stmt::While(test, invariants, body) => {
                    let measure = if self.total {
                        Some(body.decreases.as_deref().ok_or_else(|| {
                            Diagnostic::new(test.pos, "missing loop decreases clause")
                        })?)
                    } else {
                        None
                    };
                    self.invariants(state, invariants, Some("loop invariant initialization"))?;
                    if let Some(expr) = measure {
                        self.measure(state, expr)?;
                    }
                    // An arbitrary iteration may start with any values for the written locals.
                    self.freshen_writes(state, body);
                    self.invariants(state, invariants, None)?;
                    let rank = if let Some(expr) = measure {
                        // Definedness and nonnegativity hold initially and on every back edge.
                        state.assume_defined = true;
                        let before = self.measure(state, expr)?;
                        state.assume_defined = false;
                        Some((expr, before))
                    } else {
                        None
                    };
                    let test = self.expr(state, test)?;
                    let mut iteration = state.clone();
                    self.assume(&mut iteration, &test);
                    self.block(&mut iteration, body)?;
                    self.invariants(
                        &mut iteration,
                        invariants,
                        Some("loop invariant preservation"),
                    )?;
                    if let Some((expr, before)) = rank {
                        let after = self.measure(&mut iteration, expr)?;
                        self.prove(
                            &iteration,
                            expr.pos,
                            "loop decrease",
                            &format!("(bvslt {after} {before})"),
                        );
                    }
                    self.assume(state, &format!("(not {test})"));
                }
            }
        }
        Ok(())
    }

    fn freshen_writes(&mut self, state: &mut State, block: &Block) {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign(id, value) if !state.locals[*id].is_empty() => {
                    state.locals[*id] = self.fresh(value.ty);
                }
                Stmt::If(_, yes, no) => {
                    self.freshen_writes(state, yes);
                    self.freshen_writes(state, no);
                }
                Stmt::While(_, _, body) => self.freshen_writes(state, body),
                _ => {}
            }
        }
    }

    fn measure(&mut self, state: &mut State, expr: &Expr) -> Result<String, Diagnostic> {
        let value = self.expr(state, expr)?;
        self.arithmetic(
            state,
            expr.pos,
            "nonnegative measure",
            &format!("(bvsge {value} #x0000000000000000)"),
        );
        Ok(value)
    }

    fn invariants(
        &mut self,
        state: &mut State,
        invariants: &[Expr],
        goal: Option<&'static str>,
    ) -> Result<(), Diagnostic> {
        for inv in invariants {
            state.assume_defined = goal.is_none();
            let term = self.expr(state, inv)?;
            state.assume_defined = false;
            if let Some(label) = goal {
                self.prove(state, inv.pos, label, &term);
            }
            self.assume(state, &term);
        }
        Ok(())
    }

    fn expr(&mut self, state: &mut State, expr: &Expr) -> Result<String, Diagnostic> {
        match &expr.kind {
            Kind::Builtin(_, _) | Kind::Str(_) | Kind::Borrow(_) => Err(Diagnostic::new(
                expr.pos,
                "unsupported operation in scalar verification",
            )),
            Kind::Unit => Ok(String::new()),
            Kind::Bool(b) => Ok(b.to_string()),
            Kind::Not(inner) => {
                let term = self.expr(state, inner)?;
                Ok(self.bind(Ty::Bool, format!("(not {term})")))
            }
            Kind::Int(n) => Ok(integer::literal(expr.ty, *n)),
            Kind::Cast(inner) => {
                let value = self.expr(state, inner)?;
                Ok(self.cast(state, expr, inner.ty, value))
            }
            Kind::Local(i) => Ok(state.locals[*i].clone()),
            Kind::Result => Ok(state.result.clone()),
            Kind::Neg(inner) => {
                let a = self.expr(state, inner)?;
                let min = integer::literal(expr.ty, expr.ty.min() as i64);
                let compare = if expr.ty.signed() { "distinct" } else { "=" };
                self.arithmetic(
                    state,
                    expr.pos,
                    "integer overflow",
                    &format!("({compare} {a} {min})"),
                );
                Ok(self.bind(expr.ty, format!("(bvneg {a})")))
            }
            Kind::Binary(op, left, right) => {
                use Op::*;
                let a = self.expr(state, left)?;
                let b = if matches!(op, And | Or) {
                    let original = state.path.clone();
                    let test = if *op == And {
                        a.clone()
                    } else {
                        format!("(not {a})")
                    };
                    self.assume(state, &test);
                    let rhs = self.expr(state, right)?;
                    state.path =
                        self.bind(Ty::Bool, format!("(ite {test} {} {original})", state.path));
                    rhs
                } else {
                    self.expr(state, right)?
                };
                let operation = match op {
                    Add => "bvadd",
                    Sub => "bvsub",
                    Mul => "bvmul",
                    Div if left.ty.signed() => "bvsdiv",
                    Rem if left.ty.signed() => "bvsrem",
                    Div => "bvudiv",
                    Rem => "bvurem",
                    BitAnd => "bvand",
                    BitOr => "bvor",
                    BitXor => "bvxor",
                    Shl => "bvshl",
                    Shr if left.ty.signed() => "bvashr",
                    Shr => "bvlshr",
                    Lt if left.ty.signed() => "bvslt",
                    Gt if left.ty.signed() => "bvsgt",
                    Le if left.ty.signed() => "bvsle",
                    Ge if left.ty.signed() => "bvsge",
                    Lt => "bvult",
                    Gt => "bvugt",
                    Le => "bvule",
                    Ge => "bvuge",
                    Eq => "=",
                    Ne => "distinct",
                    And => "and",
                    Or => "or",
                };
                let rhs = if matches!(op, Shl | Shr) && left.ty.bits() < 64 {
                    format!("((_ extract {} 0) {b})", left.ty.bits() - 1)
                } else {
                    b.clone()
                };
                // The zero and overflow obligations below apply even to equal operands.
                let value = if matches!(op, Div | Rem) && a == b {
                    integer::literal(left.ty, i64::from(*op == Div))
                } else {
                    self.bind(expr.ty, format!("({operation} {a} {rhs})"))
                };
                match op {
                    Add | Sub | Mul => {
                        let extra = if *op == Mul { left.ty.bits() } else { 1 };
                        let wide = |v: &str| integer::extend(left.ty, v, left.ty.bits() + extra);
                        let fits = format!(
                            "(= {} ({operation} {} {}))",
                            wide(&value),
                            wide(&a),
                            wide(&b)
                        );
                        self.arithmetic(state, expr.pos, "integer overflow", &fits);
                    }
                    Shl | Shr => self.arithmetic(
                        state,
                        expr.pos,
                        "shift count out of range",
                        &format!("(bvult {b} #x{:016x})", left.ty.bits()),
                    ),
                    Div | Rem => {
                        let zero = integer::literal(left.ty, 0);
                        self.arithmetic(
                            state,
                            expr.pos,
                            "division by zero",
                            &format!("(distinct {b} {zero})"),
                        );
                        if left.ty.signed() {
                            let min = integer::literal(left.ty, left.ty.min() as i64);
                            let negative_one = integer::literal(left.ty, -1);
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
                Ok(value)
            }
            Kind::Call(id, args) => {
                let f = &self.program.functions[*id];
                let mut locals = Vec::with_capacity(args.len());
                for arg in args {
                    locals.push(self.expr(state, arg)?);
                }
                let mut call = State {
                    assume_defined: false,
                    path: state.path.clone(),
                    locals,
                    result: self.fresh(f.ret),
                };
                let first_clause = self.goals.len();
                for cond in &f.requires {
                    let pre = self.expr(&mut call, cond)?;
                    self.prove(&call, expr.pos, "call precondition", &pre);
                    self.assume(&mut call, &pre);
                }
                if self.component[self.current] == self.component[*id] {
                    // Only after proving descent may the induction hypothesis be used.
                    let measure = f
                        .body
                        .decreases
                        .as_ref()
                        .expect("ranked recursive function");
                    let after = self.measure(&mut call, measure)?;
                    let before = self.entry_measure.as_ref().expect("ranked function");
                    self.prove(
                        &call,
                        expr.pos,
                        "recursive call decrease",
                        &format!("(bvslt {after} {before})"),
                    );
                }
                for cond in &f.ensures {
                    let post = self.expr(&mut call, cond)?;
                    self.assume(&mut call, &post);
                }
                for goal in &mut self.goals[first_clause..] {
                    goal.callee = Some(&f.name);
                }
                state.path = call.path;
                Ok(call.result)
            }
        }
    }

    fn arithmetic(&mut self, state: &mut State, pos: usize, label: &'static str, condition: &str) {
        if state.assume_defined {
            // Definedness is part of the loop invariant proved on entry and every back edge.
            self.assume(state, condition);
        } else {
            self.prove(state, pos, label, condition);
        }
    }

    fn prove(&mut self, state: &State, pos: usize, label: &'static str, condition: &str) {
        self.query(
            pos,
            label,
            "unsat",
            &format!("(and {} (not {condition}))", state.path),
        );
    }

    fn query(&mut self, pos: usize, label: &'static str, expected: &'static str, condition: &str) {
        let function = &self.program.functions[self.current];
        writeln!(
            self.script,
            "; {label} at {pos}, expect {expected}\n(push 1)\n(assert {condition})\n(check-sat)"
        )
        .unwrap();
        self.goals.push(Goal {
            function,
            callee: None,
            pos,
            label,
            expected,
            end: self.script.len(),
        });
        self.script.push_str("(pop 1)\n");
    }

    fn check(self) -> Result<Verification, Diagnostic> {
        solver::check(&self.script, &self.goals)?;
        Ok(Verification {
            obligations: self.goals.len(),
            smt2: self.script,
        })
    }
}
