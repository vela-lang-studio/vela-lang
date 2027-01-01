//! Find recursion and loop-carried writes, including effects in subexpressions.
use super::{Block, Builtin, Diagnostic, Expr, Function, Kind, Stmt};

pub(super) enum Effect<'a> {
    Call(usize, &'a [Expr]),
    Write(usize),
}

pub(super) fn components(functions: &[Function], total: bool) -> Result<Vec<usize>, Diagnostic> {
    let mut calls = vec![vec![]; functions.len()];
    let mut callers = vec![vec![]; functions.len()];
    for (id, f) in functions.iter().enumerate() {
        block(&f.body, &mut |effect| {
            if let Effect::Call(next, _) = effect {
                calls[id].push(next);
            }
        });
        for &callee in &calls[id] {
            callers[callee].push(id);
        }
    }

    // Iterative Kosaraju keeps long chains of calls off the host stack.
    let mut order = Vec::new();
    let mut seen = vec![false; functions.len()];
    for root in 0..functions.len() {
        let mut stack = vec![(root, false)];
        while let Some((id, leaving)) = stack.pop() {
            if leaving {
                order.push(id);
            } else if !seen[id] {
                seen[id] = true;
                stack.push((id, true));
                stack.extend(calls[id].iter().map(|&next| (next, false)));
            }
        }
    }
    let mut group = vec![usize::MAX; functions.len()];
    for root in order.into_iter().rev() {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if group[id] == usize::MAX {
                group[id] = root;
                stack.extend(&callers[id]);
            }
        }
    }

    for (id, f) in functions.iter().enumerate() {
        if calls[id].iter().any(|&next| group[id] == group[next]) {
            if !total {
                return Err(Diagnostic::new(
                    f.pos,
                    format!("unsupported recursion in {}", f.name),
                ));
            }
            if f.body.decreases.is_none() {
                return Err(Diagnostic::new(
                    f.pos,
                    format!(
                        "missing decreases clause on recursive function '{}'",
                        f.name
                    ),
                ));
            }
        }
    }
    Ok(group)
}

pub(super) fn block(body: &Block, visit: &mut impl FnMut(Effect<'_>)) {
    for stmt in &body.stmts {
        let expr = match stmt {
            Stmt::Eval(e) | Stmt::Assert(e) | Stmt::Return(e) | Stmt::Let(_, e) => e,
            Stmt::Assign(id, e) => {
                visit(Effect::Write(*id));
                e
            }
            Stmt::If(test, yes, no) => {
                block(yes, visit);
                block(no, visit);
                test
            }
            Stmt::While(test, _, body) => {
                block(body, visit);
                test
            }
        };
        expression(expr, visit);
    }
}

pub(super) fn expression(expr: &Expr, visit: &mut impl FnMut(Effect<'_>)) {
    match &expr.kind {
        Kind::Call(_, args) | Kind::Builtin(_, args) => {
            match expr.kind {
                Kind::Call(id, _) => visit(Effect::Call(id, args)),
                Kind::Builtin(Builtin::VecPop | Builtin::VecPush | Builtin::VecSet, _) => {
                    if let Kind::Borrow(id) = args[0].kind {
                        visit(Effect::Write(id));
                    }
                }
                _ => {}
            }
            for arg in args {
                expression(arg, visit);
            }
        }
        Kind::Neg(arg) | Kind::Not(arg) => expression(arg, visit),
        Kind::Binary(_, left, right) => {
            expression(left, visit);
            expression(right, visit);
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
