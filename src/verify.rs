//! Symbolic verification over the same typed blocks as the interpreter.
mod calls;
mod sequence;
mod solver;
use crate::{Diagnostic, Program, ir::*};
use std::fmt::Write;

#[derive(Debug)]
pub struct Verification {
    pub obligations: usize,
    pub smt2: String,
    /// Whether the queries model vectors or UTF-8 text.
    pub uses_sequences: bool,
}

struct Goal<'a> {
    function: &'a Function,
    callee: Option<&'a str>,
    access: Option<[String; 2]>,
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
    uses_sequences: bool,
    uses_text: bool,
    entry_measure: Option<String>,
    current: usize,
    next: usize,
    component: Vec<usize>,
    script: String,
    goals: Vec<Goal<'a>>,
}

impl Program {
    /// Prove safety and partial correctness for scalars, vectors and UTF-8 text.
    pub fn verify(&self) -> Result<Verification, Diagnostic> {
        self.verify_ir(false)
    }

    /// Also prove termination under the modeled IR semantics, assuming sufficient resources.
    pub fn verify_total(&self) -> Result<Verification, Diagnostic> {
        self.verify_ir(true)
    }

    fn verify_ir(&self, total: bool) -> Result<Verification, Diagnostic> {
        if let Some(import) = self.first_c_import() {
            return Err(Diagnostic::new(
                import.pos,
                "unsupported C import in verification",
            ));
        }
        let mut proof = Proof {
            program: self,
            total,
            uses_sequences: false,
            uses_text: false,
            entry_measure: None,
            current: 0,
            next: 0,
            component: calls::components(&self.functions, total)?,
            script: String::new(),
            goals: vec![],
        };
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
        Ty::I64 => "(_ BitVec 64)",
        Ty::Vector | Ty::Shared | Ty::Exclusive | Ty::Str => "(Array (_ BitVec 64) (_ BitVec 64))",
        Ty::Unit => unreachable!("unit has no proof term"),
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
        self.declare(&name, ty);
        name
    }

    fn declare(&mut self, name: &str, ty: Ty) {
        writeln!(self.script, "(declare-const {name} {})", sort(ty)).unwrap();
        if matches!(ty, Ty::Vector | Ty::Shared | Ty::Exclusive | Ty::Str) {
            self.uses_sequences = true;
            self.uses_text |= ty == Ty::Str;
            let len = sequence::LENGTH;
            writeln!(
                self.script,
                "(assert (bvsge (select {name} {len}) #x0000000000000000))"
            )
            .unwrap();
        }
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
            self.declare(&format!("p{i}"), param.ty);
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
            self.freshen_outputs(&mut spec, f);
            for cond in &f.ensures {
                let post = self.expr(&mut spec, cond)?;
                self.assume(&mut spec, &post);
            }
        }
        self.block(&mut state, &f.body)?;
        self.script.push_str("(pop 1)\n");
        Ok(())
    }

    fn freshen_outputs(&mut self, state: &mut State, f: &Function) {
        state.result = self.fresh(f.ret);
        for (id, param) in f.locals[..f.params].iter().enumerate() {
            if param.ty == Ty::Exclusive {
                state.locals[id] = self.fresh(param.ty);
            }
        }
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
                    self.merge_locals(state, &a, &cond);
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
                    self.freshen_writes(state, test, body);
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

    fn merge_locals(&mut self, state: &mut State, taken: &State, cond: &str) {
        let f = &self.program.functions[self.current];
        for (id, b) in state.locals.iter_mut().enumerate() {
            let x = &taken.locals[id];
            if !x.is_empty() && !b.is_empty() && x != b {
                *b = self.bind(f.locals[id].ty, format!("(ite {cond} {x} {b})"));
            }
        }
    }

    fn freshen_writes(&mut self, state: &mut State, test: &Expr, body: &Block) {
        let f = &self.program.functions[self.current];
        let program = self.program;
        let mut freshen = |id: usize| {
            if !state.locals[id].is_empty() {
                state.locals[id] = self.fresh(f.locals[id].ty);
            }
        };
        let mut effects = |effect: calls::Effect<'_>| match effect {
            calls::Effect::Write(id) => freshen(id),
            calls::Effect::Call(callee, args) => {
                for (param, arg) in program.functions[callee].locals.iter().zip(args) {
                    if param.ty == Ty::Exclusive
                        && let Kind::Borrow(id) = arg.kind
                    {
                        freshen(id);
                    }
                }
            }
        };
        calls::expression(test, &mut effects);
        calls::block(body, &mut effects);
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
            Kind::Builtin(op, args) => self.builtin(state, *op, args, expr.pos),
            Kind::Str(text) => Ok(self.literal(text)),
            Kind::Unit => Ok(String::new()),
            Kind::Bool(b) => Ok(b.to_string()),
            Kind::Not(inner) => {
                let term = self.expr(state, inner)?;
                Ok(self.bind(Ty::Bool, format!("(not {term})")))
            }
            Kind::Int(n) => Ok(format!("#x{n:016x}")),
            Kind::Local(i) | Kind::Borrow(i) => Ok(state.locals[*i].clone()),
            Kind::Result => Ok(state.result.clone()),
            Kind::Neg(inner) => {
                let a = self.expr(state, inner)?;
                self.arithmetic(
                    state,
                    expr.pos,
                    "integer overflow",
                    &format!("(distinct {a} #x8000000000000000)"),
                );
                Ok(self.bind(Ty::I64, format!("(bvneg {a})")))
            }
            Kind::Binary(op, left, right) => {
                use Op::*;
                let a = self.expr(state, left)?;
                let b = if matches!(op, And | Or) {
                    let mut taken = state.clone();
                    let test = if *op == And {
                        a.clone()
                    } else {
                        format!("(not {a})")
                    };
                    self.assume(&mut taken, &test);
                    let rhs = self.expr(&mut taken, right)?;
                    self.merge_locals(state, &taken, &test);
                    state.path = self.bind(
                        Ty::Bool,
                        format!("(ite {test} {} {})", taken.path, state.path),
                    );
                    rhs
                } else {
                    self.expr(state, right)?
                };
                let operation = match op {
                    Add => "bvadd",
                    Sub => "bvsub",
                    Mul => "bvmul",
                    Div => "bvsdiv",
                    Rem => "bvsrem",
                    BitAnd => "bvand",
                    BitOr => "bvor",
                    BitXor => "bvxor",
                    Shl => "bvshl",
                    Shr => "bvashr",
                    Lt => "bvslt",
                    Gt => "bvsgt",
                    Le => "bvsle",
                    Ge => "bvsge",
                    Eq => "=",
                    Ne => "distinct",
                    And => "and",
                    Or => "or",
                };
                let value = self.bind(expr.ty, format!("({operation} {a} {b})"));
                match op {
                    Add | Sub | Mul => {
                        let width = if *op == Mul { 64 } else { 1 };
                        let wide = |v: &str| format!("((_ sign_extend {width}) {v})");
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
                        &format!("(bvult {b} #x0000000000000040)"),
                    ),
                    Div | Rem => {
                        self.arithmetic(
                            state,
                            expr.pos,
                            "division by zero",
                            &format!("(distinct {b} #x0000000000000000)"),
                        );
                        self.arithmetic(
                            state,
                            expr.pos,
                            "integer overflow",
                            &format!(
                                "(not (and (= {a} #x8000000000000000) (= {b} #xffffffffffffffff)))"
                            ),
                        );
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
                    result: String::new(),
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
                self.freshen_outputs(&mut call, f);
                for (i, arg) in args.iter().enumerate() {
                    if f.locals[i].ty == Ty::Exclusive {
                        let Kind::Borrow(id) = arg.kind else {
                            return Err(Diagnostic::new(arg.pos, "unsupported vector borrow"));
                        };
                        state.locals[id] = call.locals[i].clone();
                    }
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
            access: None,
            pos,
            label,
            expected,
            end: self.script.len(),
        });
        self.script.push_str("(pop 1)\n");
    }

    fn check(mut self) -> Result<Verification, Diagnostic> {
        let (logic, scope) = if self.uses_sequences {
            ("QF_AUFBV", "scalar and sequence IR")
        } else {
            ("QF_BV", "scalar IR")
        };
        let mut prelude = format!("(set-logic {logic})\n(set-option :produce-models true)\n");
        if self.total {
            writeln!(prelude, "; total correctness of {scope}").unwrap();
        }
        if self.uses_text {
            prelude.push_str(include_str!("verify/utf8.smt2"));
        }
        for goal in &mut self.goals {
            goal.end += prelude.len();
        }
        self.script.insert_str(0, &prelude);
        solver::check(&self.script, &self.goals)?;
        Ok(Verification {
            obligations: self.goals.len(),
            smt2: self.script,
            uses_sequences: self.uses_sequences,
        })
    }
}
