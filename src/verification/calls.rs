//! Find recursion and loop-carried writes, including effects in subexpressions.
use super::{Block, Builtin, Diagnostic, Expr, Function, Kind, Stmt, Ty};

// A single replacement or resize dominates every element-only write in a loop.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Change {
    Elements,
    Value,
}

pub(super) enum Effect {
    Call(usize),
    Write(usize, Change),
}

pub(super) fn components(functions: &[Function], total: bool) -> Result<Vec<usize>, Diagnostic> {
    let mut calls = vec![vec![]; functions.len()];
    let mut callers = vec![vec![]; functions.len()];
    for (id, f) in functions.iter().enumerate() {
        block(functions, &f.body, &mut |effect| {
            if let Effect::Call(next) = effect {
                calls[id].push(next);
            }
        })?;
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

pub(super) fn borrow_slot(arg: &Expr) -> Result<usize, Diagnostic> {
    if let Kind::Borrow(id) = arg.kind {
        Ok(id)
    } else {
        Err(Diagnostic::new(arg.pos, "unsupported vector borrow"))
    }
}

// Use the formal mode: an exclusive argument may be passed to a read-only parameter.
pub(super) fn write_slot(f: &Function, index: usize, arg: &Expr) -> Option<usize> {
    f.locals[index]
        .ty
        .is_exclusive()
        .then(|| arg.owner().expect("exclusive parameter has an owner"))
}

pub(super) fn block(
    functions: &[Function],
    body: &Block,
    visit: &mut impl FnMut(Effect),
) -> Result<(), Diagnostic> {
    for stmt in &body.stmts {
        let expr = match stmt {
            Stmt::Eval(e) | Stmt::Assert(e) | Stmt::Return(e) | Stmt::Let(_, e) => e,
            Stmt::Update(id, _, path, value) => {
                if let Some(e) = &path.element {
                    expression(functions, &e.index, visit)?;
                }
                visit(Effect::Write(*id, Change::Elements));
                value
            }
            Stmt::Assign(id, e) => {
                visit(Effect::Write(*id, Change::Value));
                e
            }
            Stmt::If(test, yes, no) => {
                block(functions, yes, visit)?;
                block(functions, no, visit)?;
                test
            }
            Stmt::While(test, _, body) => {
                block(functions, body, visit)?;
                test
            }
        };
        expression(functions, expr, visit)?;
    }
    Ok(())
}

pub(super) fn expression(
    functions: &[Function],
    expr: &Expr,
    visit: &mut impl FnMut(Effect),
) -> Result<(), Diagnostic> {
    let args = match &expr.kind {
        Kind::Call(id, args) => {
            visit(Effect::Call(*id));
            let callee = &functions[*id];
            for (i, arg) in args.iter().enumerate() {
                if let Some(slot) = write_slot(callee, i, arg) {
                    let change = if matches!(arg.ty, Ty::Slice(_))
                        || callee.modifies.iter().any(|r| r.param == i)
                    {
                        Change::Elements
                    } else {
                        Change::Value
                    };
                    visit(Effect::Write(slot, change));
                }
            }
            args
        }
        Kind::Builtin(op, args) => {
            use Builtin::*;
            match op {
                Host(_) => {
                    return Err(Diagnostic::new(
                        expr.pos,
                        "unsupported host operation in verification",
                    ));
                }
                VecPop | VecPush => visit(Effect::Write(borrow_slot(&args[0])?, Change::Value)),
                VecSet => visit(Effect::Write(borrow_slot(&args[0])?, Change::Elements)),
                VecNew | VecLen | VecGet | TextLen | TextByte | Read | Write | WriteErr | Print
                | Println => {}
            }
            args
        }
        Kind::Array(args) => args,
        Kind::Record(fields) => {
            for (_, field) in fields {
                expression(functions, field, visit)?;
            }
            return Ok(());
        }
        Kind::View(view) => {
            for operand in view.operands() {
                expression(functions, operand, visit)?;
            }
            return Ok(());
        }
        Kind::Length(arg)
        | Kind::Field(arg, _)
        | Kind::Cast(arg)
        | Kind::Neg(arg)
        | Kind::Not(arg) => {
            return expression(functions, arg, visit);
        }
        Kind::Index(left, right) | Kind::Binary(_, left, right) => {
            expression(functions, left, visit)?;
            return expression(functions, right, visit);
        }
        Kind::Int(_)
        | Kind::Bool(_)
        | Kind::Local(_)
        | Kind::Unit
        | Kind::Str(_)
        | Kind::Result
        | Kind::Borrow(_) => return Ok(()),
    };
    for arg in args {
        expression(functions, arg, visit)?;
    }
    Ok(())
}
