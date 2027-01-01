use super::{Diagnostic, Goal, Ty};
use std::fmt::Write as _;
use std::io::Write;
use std::process::{Command, Stdio};

fn run(script: &str) -> Result<String, Diagnostic> {
    let fail = |err: std::io::Error| Diagnostic::tool(format!("cannot run z3: {err}"));
    let mut child = Command::new("z3")
        .args(["-in", "-smt2", "-t:5000", "-T:30"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(fail)?;
    let mut input = child.stdin.take().unwrap();
    let output = std::thread::scope(|scope| {
        let writer = scope.spawn(move || input.write_all(script.as_bytes()));
        let output = child.wait_with_output().map_err(fail)?;
        writer.join().unwrap().map_err(fail)?;
        Ok(output)
    })?;
    let answers = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(Diagnostic::tool(format!(
            "z3 failed: {answers}{}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(answers.into_owned())
}

pub(super) fn check(script: &str, goals: &[Goal<'_>]) -> Result<(), Diagnostic> {
    let answers = run(script)?;
    let mut lines = answers.lines();
    for (index, goal) in goals.iter().enumerate() {
        let message = match lines.next() {
            Some(response) if response == goal.expected => continue,
            Some("unsat") => format!("{} in {}", goal.label, goal.function.name),
            Some("sat") => {
                let args = model(&script[..goal.end], goal, answers.lines().take(index + 1))?;
                let mut message = format!(
                    "{} obligation counterexample in {}({args})",
                    goal.label, goal.function.name
                );
                if let Some(callee) = goal.callee {
                    write!(message, " while calling '{callee}'").unwrap();
                }
                message
            }
            Some("unknown") => {
                let mut prefix = script[..goal.end].to_owned();
                prefix.push_str("(get-info :reason-unknown)\n");
                let replay = run(&prefix)?;
                let mut response = replay.lines();
                let same = response
                    .by_ref()
                    .take(index + 1)
                    .eq(answers.lines().take(index + 1));
                if same
                    && response.next() == Some("(:reason-unknown \"timeout\")")
                    && response.next().is_none()
                {
                    "solver timeout".into()
                } else {
                    "solver returned unknown".into()
                }
            }
            Some("timeout") => "solver timeout".into(),
            Some(other) => format!("unexpected z3 output: {other}"),
            None => "missing solver response".into(),
        };
        return Err(Diagnostic::new(goal.pos, message));
    }
    if lines.next().is_some() {
        return Err(Diagnostic::tool("unexpected z3 output"));
    }
    Ok(())
}

// Replay only the failing prefix. SMT-LIB permits value queries after a satisfiable check.
fn model<'a>(
    script: &str,
    goal: &Goal<'_>,
    responses: impl Iterator<Item = &'a str>,
) -> Result<String, Diagnostic> {
    let f = goal.function;
    if f.params == 0 {
        return Ok(String::new());
    }
    let invalid = || Diagnostic::new(goal.pos, "invalid z3 counterexample");
    let mut replay = script.to_owned();
    for i in 0..f.params {
        writeln!(replay, "(get-value (p{i}))").unwrap();
    }
    let values = run(&replay)?;
    let mut lines = values.lines();
    for response in responses {
        if lines.next() != Some(response) {
            return Err(invalid());
        }
    }
    let mut args = vec![];
    for (i, param) in f.locals[..f.params].iter().enumerate() {
        let value = lines
            .next()
            .and_then(|line| line.strip_prefix(&format!("((p{i} ")))
            .and_then(|line| line.strip_suffix("))"))
            .and_then(|raw| decode(raw, param.ty))
            .ok_or_else(invalid)?;
        args.push(format!("{}={value}", param.name));
    }
    if lines.next().is_some() {
        return Err(invalid());
    }
    Ok(args.join(", "))
}

fn decode(raw: &str, ty: Ty) -> Option<String> {
    match ty {
        Ty::Bool => Some(raw.parse::<bool>().ok()?.to_string()),
        t if t.is_integer() && raw.len() == 2 + t.bits() as usize / 4 => {
            let digits = raw.strip_prefix("#x")?;
            if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let bits = i128::from_str_radix(digits, 16).ok()?;
            let value = if t.signed() && bits > t.max() {
                bits - (1i128 << t.bits())
            } else {
                bits
            };
            Some(value.to_string())
        }
        _ => None,
    }
}
