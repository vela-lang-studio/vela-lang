//! Symbolic verification over the same typed blocks as the interpreter.
mod arrays;
mod calls;
mod frame;
pub(crate) mod lean;
mod records;
mod scalar;
mod sequence;
mod solver;
use crate::{Diagnostic, Program, ir::*};
use std::{collections::HashMap, fmt::Write};

#[derive(Debug)]
pub struct Verification {
    pub obligations: usize,
    pub smt2: String,
    /// Whether the queries model vectors or UTF-8 text.
    pub uses_sequences: bool,
    pub uses_records: bool,
    pub uses_arrays: bool,
}

impl Verification {
    pub fn scope(&self) -> &'static str {
        Self::model(self.uses_sequences, self.uses_records, self.uses_arrays).1
    }

    fn model(sequences: bool, records: bool, arrays: bool) -> (&'static str, &'static str) {
        match (sequences, records, arrays) {
            (true, true, true) => ("QF_AUFBV", "scalar, struct, array and sequence IR"),
            (true, false, true) => ("QF_AUFBV", "scalar, array and sequence IR"),
            (false, true, true) => ("QF_BV", "scalar, struct and array IR"),
            (false, false, true) => ("QF_BV", "scalar and array IR"),
            (true, true, false) => ("QF_AUFBV", "scalar, struct and sequence IR"),
            (true, false, false) => ("QF_AUFBV", "scalar and sequence IR"),
            (false, true, false) => ("QF_BV", "scalar and struct IR"),
            (false, false, false) => ("QF_BV", "scalar IR"),
        }
    }
}

struct Goal<'a> {
    records: &'a [Record],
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
    ranges: Vec<frame::Range>,
}

struct Proof<'a> {
    program: &'a Program,
    total: bool,
    uses_sequences: bool,
    uses_text: bool,
    entry_measure: Option<String>,
    dividends: HashMap<usize, String>,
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
            dividends: HashMap::new(),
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

fn sort(records: &[Record], ty: Ty) -> std::borrow::Cow<'static, str> {
    match ty {
        Ty::Bool => "Bool".into(),
        Ty::Record(id) => format!("(_ BitVec {})", records[id].size * 8).into(),
        Ty::Array(a) => format!("(_ BitVec {})", a.size() * 8).into(),
        Ty::I8 | Ty::U8 => "(_ BitVec 8)".into(),
        Ty::I16 | Ty::U16 => "(_ BitVec 16)".into(),
        Ty::I32 | Ty::U32 => "(_ BitVec 32)".into(),
        Ty::I64 | Ty::U64 => "(_ BitVec 64)".into(),
        Ty::Str => "(Array (_ BitVec 64) (_ BitVec 64))".into(),
        Ty::Slice(_) | Ty::Vector(_) | Ty::VectorRef(_) => {
            unreachable!("vectors use indexed functions")
        }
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
        if ty.is_owner() || ty.is_borrow() {
            let element = ty.sequence_element();
            self.declare_sequence(name, element);
            if matches!(ty, Ty::Slice(_)) {
                // Every slice origin enforces this byte limit, including vector windows.
                let limit = scalar::literal(Ty::I64, Array::max_count(element));
                writeln!(self.script, "(assert (bvule {name}_len {limit}))").unwrap();
            }
            return;
        }
        writeln!(
            self.script,
            "(declare-const {name} {})",
            sort(&self.program.records, ty)
        )
        .unwrap();
        if ty == Ty::Str {
            self.uses_sequences = true;
            self.uses_text = true;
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
        writeln!(
            self.script,
            "(define-fun {name} () {} {term})",
            sort(&self.program.records, ty)
        )
        .unwrap();
        name
    }

    fn assume(&mut self, state: &mut State, term: &str) {
        state.path = self.bind(Ty::Bool, format!("(and {} {term})", state.path));
    }

    fn function(&mut self, f: &'a Function) -> Result<(), Diagnostic> {
        self.dividends.clear();
        writeln!(self.script, "(push 1)\n; {}", f.name).unwrap();
        for (i, param) in f.locals[..f.params].iter().enumerate() {
            self.declare(&format!("p{i}"), param.ty);
        }
        let mut state = State {
            ranges: Vec::new(),
            assume_defined: false,
            path: "true".into(),
            locals: (0..f.params).map(|i| format!("p{i}")).collect(),
            result: String::new(),
        };
        for cond in &f.requires {
            let pre = self.expr(&mut state, cond)?;
            if self.program.main == Some(self.current) {
                self.prove(&state, cond.pos, "main precondition", &pre);
            }
            self.assume(&mut state, &pre);
        }
        self.query(f.pos, "inconsistent preconditions", "sat", &state.path);
        self.ranges(&mut state, f)?;
        self.capture(&mut state, f)?;
        state.locals.resize(f.locals.len(), String::new());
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
            spec.ranges.clear();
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

    fn capture(&mut self, state: &mut State, f: &Function) -> Result<(), Diagnostic> {
        // Both the callee and each caller bind old values before an exclusive
        // parameter is replaced with an unconstrained output.
        for (slot, expr) in f.entry_values() {
            debug_assert_eq!(slot, state.locals.len());
            let value = self.expr(state, expr)?;
            state.locals.push(value);
        }
        Ok(())
    }

    fn freshen_outputs(&mut self, state: &mut State, f: &Function) {
        state.result = self.fresh(f.ret);
        for (id, param) in f.locals[..f.params].iter().enumerate() {
            if param.ty.is_exclusive() {
                self.freshen(state, id, param.ty, calls::Change::Value);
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
                Stmt::Update(i, Ty::Slice(_), path, value) => {
                    let e = path.element.as_ref().expect("slice store");
                    self.slice_set(state, *i, e, value)?;
                }
                Stmt::Update(i, ty, path, value) => {
                    let original = state.locals[*i].clone();
                    let replacement = if let Some(e) = &path.element {
                        let data = records::extract(&original, path.offset, path.size);
                        self.array_set(state, data, e, value)?
                    } else {
                        self.expr(state, value)?
                    };
                    let updated = match ty {
                        Ty::Record(id) => records::replace(
                            self.program.records[*id].size,
                            path.offset,
                            path.size,
                            original,
                            replacement,
                        ),
                        Ty::Array(_) => replacement,
                        _ => unreachable!("type-checked aggregate"),
                    };
                    state.locals[*i] = self.bind(*ty, updated);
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
                    self.freshen_writes(state, test, body, invariants)?;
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
                let ty = f.locals[id].ty;
                *b = if ty.is_owner() || ty.is_borrow() {
                    self.sequence(
                        &format!("(ite {cond} {x}_len {b}_len)"),
                        ty.sequence_element(),
                        format!("(ite {cond} ({x} i) ({b} i))"),
                    )
                } else {
                    self.bind(ty, format!("(ite {cond} {x} {b})"))
                };
            }
        }
    }

    fn freshen_writes(
        &mut self,
        state: &mut State,
        test: &Expr,
        body: &Block,
        invariants: &[Expr],
    ) -> Result<(), Diagnostic> {
        let functions = &self.program.functions;
        let f = &functions[self.current];
        let mut changes = vec![None; state.locals.len()];
        let mut record = |effect| {
            if let calls::Effect::Write(id, change) = effect {
                changes[id] = changes[id].max(Some(change));
            }
        };
        calls::expression(functions, test, &mut record)?;
        calls::block(functions, body, &mut record)?;
        for (id, change) in changes.iter().copied().enumerate() {
            if let Some(change) = change
                && !state.locals[id].is_empty()
            {
                self.freshen(state, id, f.locals[id].ty, change);
            }
        }
        self.conserved_remainders(state, body, invariants, &changes);
        Ok(())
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
            Kind::Builtin(op, args) => self.builtin(state, *op, args, expr),
            Kind::Str(text) => Ok(self.literal(text)),
            Kind::Unit => Ok(String::new()),
            Kind::Bool(b) => Ok(b.to_string()),
            Kind::Not(inner) => {
                let term = self.expr(state, inner)?;
                Ok(self.bind(Ty::Bool, format!("(not {term})")))
            }
            Kind::Array(elements) => self.array(state, expr.ty, elements),
            Kind::View(view) => Ok(self.view(state, view, expr.pos)?.0),
            Kind::Length(base) => {
                let data = self.expr(state, base)?;
                if matches!(base.ty, Ty::Slice(_)) {
                    Ok(sequence::length(&data, base.ty))
                } else {
                    Ok(scalar::literal(Ty::I64, i64::from(base.ty.array().count)))
                }
            }
            Kind::Index(base, i) if matches!(base.ty, Ty::Slice(_)) => {
                let data = self.expr(state, base)?;
                let i = self.expr(state, i)?;
                let len = sequence::length(&data, base.ty);
                self.index(state, expr.pos, "array index out of bounds", &i, &len);
                Ok(self.bind(expr.ty, format!("({data} {i})")))
            }
            Kind::Index(base, i) => self.array_get(state, base, i, expr.pos),
            Kind::Record(fields) => self.construct(state, expr.ty, fields),
            Kind::Field(base, index) => {
                let value = self.expr(state, base)?;
                let record = self.program.record(base.ty);
                Ok(self.bind(expr.ty, records::select(&record.fields[*index], &value)))
            }
            Kind::Int(n) => Ok(scalar::literal(expr.ty, *n)),
            Kind::Cast(inner) => {
                let value = self.expr(state, inner)?;
                Ok(self.cast(state, expr, inner.ty, value))
            }
            Kind::Local(i) | Kind::Borrow(i) => Ok(state.locals[*i].clone()),
            Kind::Result => Ok(state.result.clone()),
            Kind::Neg(inner) => {
                let a = self.expr(state, inner)?;
                Ok(self.negate(state, expr, &a))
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
                Ok(self.binary(state, expr, *op, left.ty, &a, &b))
            }
            Kind::Call(id, args) => {
                let f = &self.program.functions[*id];
                let (locals, outputs) = self.arguments(state, f, args)?;
                let mut call = State {
                    ranges: Vec::new(),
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
                self.ranges(&mut call, f)?;
                self.capture(&mut call, f)?;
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
                self.write_back(state, &mut call, outputs, expr.pos);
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
            records: &self.program.records,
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
        let uses_records = !self.program.records.is_empty();
        let uses_arrays = !self.program.arrays.is_empty();
        let (logic, scope) = Verification::model(self.uses_sequences, uses_records, uses_arrays);
        let mut prelude = format!("(set-logic {logic})\n(set-option :produce-models true)\n");
        if self.total {
            writeln!(prelude, "; total correctness of {scope}").unwrap();
        }
        if self.uses_text {
            prelude.push_str(include_str!("utf8.smt2"));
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
            uses_records,
            uses_arrays,
        })
    }
}
