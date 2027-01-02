mod amd64;
mod elf;
use crate::verification::lean;
use crate::{Diagnostic, compile, ir::*};

#[derive(Debug)]
pub struct Certificate {
    pub object: Vec<u8>,
    pub lean: String,
    pub symbol: String,
}

pub fn certify(source: &str, proof: Option<&str>) -> Result<Certificate, Diagnostic> {
    build(source, None, proof)
}

pub fn check_certificate(
    source: &str,
    object: &[u8],
    proof: Option<&str>,
) -> Result<Certificate, Diagnostic> {
    build(source, Some(object), proof)
}

struct Call<'a> {
    helper: &'a Function,
    prefix: &'a [Stmt],
    args: &'a [Expr],
    binding: Option<(usize, &'a [Stmt])>,
}

impl Call<'_> {
    fn reflect(&self, f: &Function) -> Result<(String, &'static str, &'static str), Diagnostic> {
        // The prefix, the call itself and the continuation share the caller's budget.
        let remaining = 255usize
            .checked_sub(self.prefix.len())
            .ok_or_else(|| Diagnostic::tool("certificate statement depth exceeds 256"))?;
        let (mut declarations, next, translation) = if !self.prefix.is_empty() {
            let actions = self
                .prefix
                .iter()
                .map(|stmt| match stmt {
                    Stmt::Let(id, value) if supports_scalar(value.ty) => {
                        Ok(format!(".bind {id} ({})", reflect(value, f)?))
                    }
                    Stmt::Assign(id, value) if *id >= f.params && supports_scalar(value.ty) => {
                        Ok(format!(".write {id} ({})", reflect(value, f)?))
                    }
                    Stmt::Assert(test) => Ok(format!(".check ({})", reflect(test, f)?)),
                    _ => Err(Diagnostic::tool("unsupported certified call prefix")),
                })
                .collect::<Result<Vec<_>, _>>()?
                .join(", ");
            (
                format!("def prologue : Calls.Prefix := [{actions}]\n"),
                " continuation prologue",
                "translationFrom prologue continuation",
            )
        } else if self.binding.is_some() {
            (
                String::new(),
                " continuation",
                "translationWith continuation",
            )
        } else {
            return Ok((String::new(), "", "translation"));
        };
        let suffix = if let Some((slot, rest)) = self.binding {
            let width = if narrow(self.helper.ret) {
                format!("some .{}", self.helper.ret.name())
            } else {
                "none".into()
            };
            format!(
                "some ⟨{slot}, {}, {width}⟩",
                reflect_block(rest, remaining, f)?
            )
        } else {
            "none".into()
        };
        declarations.push_str(&format!("def continuation : Calls.Suffix := {suffix}\n"));
        Ok((declarations, next, translation))
    }
}

fn build(
    source: &str,
    supplied: Option<&[u8]>,
    proof: Option<&str>,
) -> Result<Certificate, Diagnostic> {
    let program = compile(source)?;
    let first = program.exported.start;
    let (function, helper) = match &program.functions[program.exported.clone()] {
        [f] if f.abi == Abi::ExportC => (f, None),
        [f] => return Err(Diagnostic::new(f.pos, "unsupported certified function")),
        [f, h] if f.abi == Abi::ExportC && h.abi == Abi::Xeno => (f, Some((first + 1, h))),
        [h, f] if f.abi == Abi::ExportC && h.abi == Abi::Xeno => (f, Some((first, h))),
        _ => return Err(Diagnostic::tool("unsupported certified function set")),
    };
    check_signature(function)?;
    let body = &function.body.stmts;
    let pre = reflect_list(&function.requires, function)?;
    let loop_pos = body.iter().rev().find_map(|stmt| match stmt {
        Stmt::While(test, ..) => Some(test.pos),
        _ => None,
    });
    let (term, scope, extra, call) = if let Some((id, h)) = helper {
        check_signature(h)?;
        let at = body
            .iter()
            .position(|stmt| match stmt {
                Stmt::Return(value) | Stmt::Let(_, value) => matches!(value.kind, Kind::Call(..)),
                _ => false,
            })
            .ok_or_else(|| Diagnostic::new(function.pos, "expected a certified call"))?;
        let (prefix, at_call) = body.split_at(at);
        let (value, binding) = match at_call {
            [Stmt::Return(value)] => (value, None),
            [Stmt::Let(slot, value), rest @ ..] => (value, Some((*slot, rest))),
            _ => return Err(Diagnostic::new(function.pos, "expected a certified call")),
        };
        let Kind::Call(target, args) = &value.kind else {
            return Err(Diagnostic::new(value.pos, "expected a certified call"));
        };
        if *target != id {
            return Err(Diagnostic::new(
                function.pos,
                "expected a call to the local helper",
            ));
        }
        let term = format!(
            "[{}], ⟨[{}], {}, [{}]⟩",
            reflect_list(args, function)?,
            reflect_list(&h.requires, h)?,
            reflect_block(&h.body.stmts, 256, h)?,
            reflect_list(&h.ensures, h)?,
        );
        (
            term,
            "Calls.",
            concat!(
                include_str!("../../../proof/Prefix.lean"),
                "\n",
                include_str!("../../../proof/Calls.lean")
            ),
            Some(Call {
                helper: h,
                prefix,
                args,
                binding,
            }),
        )
    } else if let Some(pos) = loop_pos {
        (
            reflect_loop(body, function, pos)?,
            "Loop.",
            concat!(
                include_str!("../../../proof/Loop.lean"),
                "\n",
                include_str!("../../../proof/Steps.lean")
            ),
            None,
        )
    } else {
        (reflect_block(body, 256, function)?, "", "", None)
    };
    let (suffix, next, translation) = match &call {
        Some(call) => call.reflect(function)?,
        None => (String::new(), "", "translation"),
    };
    let post = reflect_list(&function.ensures, function)?;
    let stack_measure = if call.is_some() {
        format!(
            "-- Bound in words for the complete call, including the caller after return.\ndef objectStackWords : Nat := subject.stackWords{next}\n"
        )
    } else {
        String::new()
    };
    let code = amd64::encode(function, call)?;
    let object = elf::object(source, &function.name, &code);
    let bytes = supplied.unwrap_or(&object);
    if bytes != object {
        return Err(Diagnostic::tool(
            "certified object mismatch: source or ELF bytes changed",
        ));
    }
    let text = &bytes[elf::TEXT..elf::TEXT + code.len()];
    let translated = format!("{scope}{translation} subject text (by rfl)");
    let theorem = if let Some(term) = proof {
        let longest = term
            .split('"')
            .skip(1)
            .map(|s| s.bytes().take_while(|&ch| ch == b'#').count())
            .max()
            .unwrap_or(0);
        let delimiter = "#".repeat(longest + 1);
        format!(
            r#"
theorem user_contract : {scope}Meets subject{next} := inputProof r{delimiter}"{term}"{delimiter}

set_option maxRecDepth 16384 in
theorem object_correct : {scope}Certified subject text{next} :=
  {scope}link ({translated}) user_contract"#
        )
    } else {
        program.verify_total()?;
        format!(
            "set_option maxRecDepth 16384 in
theorem object_correct : {scope}Preserves subject text{next} := {translated}"
        )
    };
    let mut lean = format!(
        "{model}\n{extra}\n{suffix}def subject : {scope}Function := ⟨[{pre}], {term}, [{post}]⟩\n{stack_measure}def text : List Nat := instructionBytes{text:?}\n\n{theorem}\n\nend Xeno\n",
        model = include_str!("../../../proof/Compiler.lean")
    );
    lean::check(&mut lean, loop_pos.is_some())?;
    Ok(Certificate {
        object,
        lean,
        symbol: function.name.clone(),
    })
}

fn narrow(ty: Ty) -> bool {
    ty.is_integer() && ty.bits() < 64
}

fn supports_scalar(ty: Ty) -> bool {
    ty == Ty::Bool || ty.is_integer()
}

fn check_signature(function: &Function) -> Result<(), Diagnostic> {
    if !function.ret.is_integer() || function.params > 6 {
        return Err(Diagnostic::new(
            function.pos,
            "unsupported certified function",
        ));
    }
    if let Some(range) = function.modifies.first() {
        return Err(Diagnostic::new(
            range.pos,
            "unsupported modifies clause in a certified object",
        ));
    }
    if function.locals[..function.params]
        .iter()
        .any(|p| !p.ty.is_integer())
    {
        return Err(Diagnostic::new(
            function.pos,
            "certified parameters must be integers",
        ));
    }
    if let Some(value) = function.captures.first() {
        return Err(Diagnostic::new(
            value.pos,
            "unsupported old expression in a certified object",
        ));
    }
    if let Some(measure) = &function.body.decreases {
        return Err(Diagnostic::new(
            measure.pos,
            "unsupported decreases clause in a certified object",
        ));
    }
    Ok(())
}

fn reflect_loop(body: &[Stmt], f: &Function, pos: usize) -> Result<String, Diagnostic> {
    let placement = || Diagnostic::new(pos, "unsupported certified loop placement");
    let [
        declarations @ ..,
        Stmt::While(test, invariants, inner),
        Stmt::Return(result),
    ] = body
    else {
        return Err(placement());
    };
    let mut budget = 256usize
        .checked_sub(body.len())
        .ok_or_else(|| Diagnostic::new(pos, "certificate statement depth exceeds 256"))?;
    let mut locals = String::new();
    for declaration in declarations {
        let Stmt::Let(id, value) = declaration else {
            return Err(placement());
        };
        if !value.ty.is_integer() {
            return Err(Diagnostic::new(
                value.pos,
                "certified loop locals must be integers",
            ));
        }
        let init = reflect(value, f)?;
        locals = if locals.is_empty() {
            format!(".first {id} ({init})")
        } else {
            format!(".more ({locals}) {id} ({init})")
        };
    }
    if locals.is_empty() {
        return Err(placement());
    }
    let changes = reflect_updates(&inner.stmts, f, pos, &mut budget)?;
    if invariants.is_empty() {
        return Err(Diagnostic::new(
            test.pos,
            "missing loop invariant in certified function",
        ));
    }
    let measure = inner
        .decreases
        .as_deref()
        .ok_or_else(|| Diagnostic::new(test.pos, "missing loop decreases clause"))?;
    Ok(format!(
        "({locals}), [{}], ({}), ({}), ({changes}), ({})",
        reflect_list(invariants, f)?,
        reflect(measure, f)?,
        reflect(test, f)?,
        reflect(result, f)?,
    ))
}

// Both arms consume the same budget. A continuation appears once after the join.
fn reflect_updates(
    body: &[Stmt],
    f: &Function,
    pos: usize,
    budget: &mut usize,
) -> Result<String, Diagnostic> {
    *budget = budget
        .checked_sub(body.len())
        .ok_or_else(|| Diagnostic::new(pos, "certificate statement depth exceeds 256"))?;
    let mut term = String::new();
    for stmt in body {
        match stmt {
            Stmt::Assign(id, value) if *id >= f.params && value.ty.is_integer() => {
                term.push_str(&format!(".write {id} ({}) (", reflect(value, f)?));
            }
            Stmt::If(test, yes, no) => {
                term.push_str(&format!(
                    ".choose ({}) ({}) ({}) (",
                    reflect(test, f)?,
                    reflect_updates(&yes.stmts, f, test.pos, budget)?,
                    reflect_updates(&no.stmts, f, test.pos, budget)?,
                ));
            }
            _ => return Err(Diagnostic::new(pos, "unsupported certified loop body")),
        }
    }
    term.push_str(".done");
    term.push_str(&")".repeat(body.len()));
    Ok(term)
}

fn reflect_block(body: &[Stmt], budget: usize, f: &Function) -> Result<String, Diagnostic> {
    if body.is_empty() {
        return Ok(".fallthrough".into());
    }
    let next = budget
        .checked_sub(1)
        .ok_or_else(|| Diagnostic::tool("certificate statement depth exceeds 256"))?;
    let block = |stmts| reflect_block(stmts, next, f);
    match body {
        [Stmt::Return(v)] => Ok(format!(".ret ({})", reflect(v, f)?)),
        [Stmt::Let(id, value), rest @ ..] => Ok(format!(
            ".bind {id} ({}) ({})",
            reflect(value, f)?,
            block(rest)?
        )),
        [Stmt::Assign(id, value), rest @ ..] => Ok(format!(
            ".write {id} ({}) ({})",
            reflect(value, f)?,
            block(rest)?
        )),
        [Stmt::Assert(c), rest @ ..] => Ok(format!(
            ".choose ({}) ({}) .trap",
            reflect(c, f)?,
            block(rest)?
        )),
        [Stmt::If(c, yes, no), rest @ ..] => {
            // An immediately returning arm leaves exactly one path to the suffix.
            let (other, tail) = if yes.returns && no.stmts.is_empty() {
                (rest, &[][..])
            } else {
                (&no.stmts[..], rest)
            };
            let branch = format!(
                ".choose ({}) ({}) ({})",
                reflect(c, f)?,
                block(&yes.stmts)?,
                block(other)?
            );
            if tail.is_empty() {
                Ok(branch)
            } else {
                Ok(format!(".seq ({branch}) ({})", block(tail)?))
            }
        }
        _ => Err(Diagnostic::tool("unsupported certified function body")),
    }
}

fn reflect_list(list: &[Expr], f: &Function) -> Result<String, Diagnostic> {
    Ok(list
        .iter()
        .map(|e| reflect(e, f))
        .collect::<Result<Vec<_>, _>>()?
        .join(", "))
}

fn format_type(ty: Ty) -> String {
    if narrow(ty) {
        format!("(.narrow .{})", ty.name())
    } else {
        format!(".{}", ty.name())
    }
}

fn low_bits(ty: Ty, value: String) -> String {
    if narrow(ty) {
        format!(".unary (.low .{}) ({value})", ty.name())
    } else {
        value
    }
}

fn cast(source: Ty, target: Ty, value: String) -> String {
    format!(
        ".unary (.cast {} {}) ({value})",
        format_type(source),
        format_type(target)
    )
}

fn arithmetic(ty: Ty, op: &str, left: &str, right: &str) -> String {
    let (name, carrier) = if ty.signed() {
        ("arith", Ty::I64)
    } else {
        ("unsigned", Ty::U64)
    };
    let value = format!(".bin (.{name} .{op}) ({left}) ({right})");
    if narrow(ty) {
        cast(carrier, ty, value)
    } else {
        value
    }
}

fn reflect(expr: &Expr, f: &Function) -> Result<String, Diagnostic> {
    if !supports_scalar(expr.ty) {
        return Err(Diagnostic::new(
            expr.pos,
            "unsupported certified expression",
        ));
    }
    match &expr.kind {
        Kind::Local(id) if *id >= f.params => Ok(format!(".var {id}")),
        Kind::Local(id) => Ok(low_bits(
            expr.ty,
            format!(".arg .{}", ["rdi", "rsi", "rdx", "rcx", "r8", "r9"][*id]),
        )),
        Kind::Result => Ok(low_bits(expr.ty, ".result".into())),
        Kind::Int(n) if expr.ty.signed() => Ok(format!(".lit (BitVec.ofInt 64 ({n}))")),
        Kind::Int(n) if expr.ty.is_integer() => Ok(format!(".lit (BitVec.ofNat 64 {})", *n as u64)),
        Kind::Bool(value) => Ok(format!(".lit {}", u8::from(*value))),
        Kind::Cast(v) => Ok(cast(v.ty, expr.ty, reflect(v, f)?)),
        Kind::Neg(v) => Ok(arithmetic(v.ty, "sub", ".lit 0", &reflect(v, f)?)),
        Kind::Not(v) => Ok(format!(".bin (.cmp .eq) (.lit 0) ({})", reflect(v, f)?)),
        Kind::Binary(Op::And, a, b) => Ok(format!(
            ".choose ({}) ({}) (.lit 0)",
            reflect(a, f)?,
            reflect(b, f)?
        )),
        Kind::Binary(Op::Or, a, b) => Ok(format!(
            ".choose ({}) (.lit 1) ({})",
            reflect(a, f)?,
            reflect(b, f)?
        )),
        Kind::Binary(op, a, b) => {
            let left = reflect(a, f)?;
            let right = reflect(b, f)?;
            let name = match op {
                Op::Add => return Ok(arithmetic(a.ty, "add", &left, &right)),
                Op::Sub => return Ok(arithmetic(a.ty, "sub", &left, &right)),
                Op::Mul => return Ok(arithmetic(a.ty, "mul", &left, &right)),
                Op::BitAnd => "logic .band",
                Op::BitOr => "logic .bor",
                Op::BitXor => "logic .bxor",
                Op::Eq => "cmp .eq",
                Op::Ne => "cmp .ne",
                Op::Lt if !a.ty.signed() => "ucmp .lt",
                Op::Le if !a.ty.signed() => "ucmp .le",
                Op::Gt if !a.ty.signed() => "ucmp .gt",
                Op::Ge if !a.ty.signed() => "ucmp .ge",
                Op::Lt => "cmp .lt",
                Op::Le => "cmp .le",
                Op::Gt => "cmp .gt",
                Op::Ge => "cmp .ge",
                Op::Shl | Op::Shr if narrow(a.ty) => {
                    let shift = match op {
                        Op::Shl => "left",
                        _ if a.ty.signed() => "right",
                        _ => "logical",
                    };
                    return Ok(low_bits(
                        a.ty,
                        format!(
                            ".bin (.shift .{shift} (some .{})) ({left}) ({right})",
                            a.ty.name()
                        ),
                    ));
                }
                Op::Shl => "shift .left",
                Op::Shr if !a.ty.signed() => "shift .logical",
                Op::Div if !a.ty.signed() => "udiv .quot",
                Op::Rem if !a.ty.signed() => "udiv .rem",
                Op::Div if narrow(a.ty) => {
                    return Ok(cast(
                        Ty::I64,
                        a.ty,
                        format!(".bin (.div .quot) ({left}) ({right})"),
                    ));
                }
                Op::Rem if narrow(a.ty) => {
                    return Ok(format!(".bin (.nrem .{}) ({left}) ({right})", a.ty.name()));
                }
                Op::Div => "div .quot",
                Op::Rem => "div .rem",
                Op::Shr => "shift .right",
                _ => return Err(Diagnostic::new(expr.pos, "unsupported certified operation")),
            };
            Ok(format!(".bin (.{name}) ({left}) ({right})"))
        }
        _ => Err(Diagnostic::new(
            expr.pos,
            "unsupported certified expression",
        )),
    }
}
