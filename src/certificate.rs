mod elf;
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

fn build(
    source: &str,
    supplied: Option<&[u8]>,
    proof: Option<&str>,
) -> Result<Certificate, Diagnostic> {
    let program = compile(source)?;
    let [function] = &program.functions[..] else {
        return Err(Diagnostic::tool("expected one function"));
    };
    let unsupported = || Diagnostic::new(function.pos, "unsupported certified function");
    if function.abi != Abi::ExportC || function.ret != Ty::I64 || function.params > 6 {
        return Err(unsupported());
    }
    if function.locals[..function.params]
        .iter()
        .any(|p| p.ty != Ty::I64)
    {
        return Err(Diagnostic::new(
            function.pos,
            "certified parameters must be i64",
        ));
    }
    let body = &function.body.stmts;
    let pre = reflect_predicates(&function.requires)?;
    let term = reflect_block(body, 256)?;
    let post = reflect_predicates(&function.ensures)?;
    let mut code = Vec::new();
    encode_predicates(&function.requires, &mut code)?;
    encode_block(body, &mut code)?;
    if !function.ensures.is_empty() {
        code.extend([0x49, 0x89, 0xc2]); // mov r10, rax
        encode_predicates(&function.ensures, &mut code)?;
        code.extend([0x4c, 0x89, 0xd0]); // mov rax, r10
    }
    code.push(0xc3);
    let object = elf::object(source, &function.name, &code);
    let bytes = supplied.unwrap_or(&object);
    if bytes != object {
        return Err(Diagnostic::tool(
            "certified object mismatch: source or ELF bytes changed",
        ));
    }
    let text = &bytes[elf::TEXT..elf::TEXT + code.len()];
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
theorem user_contract : Meets subject := inputProof r{delimiter}"{term}"{delimiter}

set_option maxRecDepth 8192 in
theorem object_correct : Certified subject text :=
  link (translation subject text (by rfl)) user_contract"#
        )
    } else {
        program.verify()?;
        "set_option maxRecDepth 8192 in
theorem object_correct : Preserves subject text := translation subject text (by rfl)"
            .to_owned()
    };
    let lean = format!(
        "{model}\ndef subject : Function := ⟨[{pre}], {term}, [{post}]⟩\ndef text : List Nat := {text:?}\n\n{theorem}\n\nend Vela\n#print axioms Vela.object_correct\n",
        model = include_str!("../proof/Compiler.lean")
    );
    check_lean(&lean)?;
    Ok(Certificate {
        object,
        lean,
        symbol: function.name.clone(),
    })
}

fn check_lean(source: &str) -> Result<(), Diagnostic> {
    let fail = |e: std::io::Error| Diagnostic::tool(format!("cannot check Lean certificate: {e}"));
    let dir = tempfile::tempdir().map_err(fail)?;
    std::fs::write(dir.path().join("Vela.lean"), source).map_err(fail)?;
    let output = std::process::Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Vela.lean"])
        .output()
        .map_err(fail)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = stdout.trim();
    let clean = report == "'Vela.object_correct' does not depend on any axioms"
        || report
            .strip_prefix("'Vela.object_correct' depends on axioms: [")
            .and_then(|names| names.strip_suffix(']'))
            .is_some_and(|names| {
                names
                    .split(',')
                    .all(|n| matches!(n.trim(), "propext" | "Quot.sound" | "Classical.choice"))
            });
    if !output.status.success() || !output.stderr.is_empty() || !clean {
        return Err(Diagnostic::tool(format!(
            "Lean certificate rejected: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

fn otherwise<'a>(block: &'a Block, rest: &'a [Stmt]) -> Result<&'a [Stmt], Diagnostic> {
    if block.stmts.is_empty() {
        Ok(rest)
    } else if rest.is_empty() {
        Ok(&block.stmts)
    } else {
        Err(Diagnostic::tool("unsupported certified fallthrough"))
    }
}

fn reflect_block(body: &[Stmt], budget: usize) -> Result<String, Diagnostic> {
    let next = budget
        .checked_sub(1)
        .ok_or_else(|| Diagnostic::tool("certificate statement depth exceeds 256"))?;
    match body {
        [Stmt::Return(v)] => reflect(v),
        [Stmt::Assert(c), rest @ ..] => Ok(format!(
            ".choose ({}) ({}) .trap",
            reflect(c)?,
            reflect_block(rest, next)?
        )),
        [Stmt::If(c, yes, no), rest @ ..] => Ok(format!(
            ".choose ({}) ({}) ({})",
            reflect(c)?,
            reflect_block(&yes.stmts, next)?,
            reflect_block(otherwise(no, rest)?, next)?
        )),
        _ => Err(Diagnostic::tool("unsupported certified function body")),
    }
}

fn reflect_predicates(list: &[Expr]) -> Result<String, Diagnostic> {
    Ok(list
        .iter()
        .map(reflect)
        .collect::<Result<Vec<_>, _>>()?
        .join(", "))
}

fn reflect(expr: &Expr) -> Result<String, Diagnostic> {
    match &expr.kind {
        Kind::Local(id) => Ok(format!(
            ".arg .{}",
            ["rdi", "rsi", "rdx", "rcx", "r8", "r9"][*id]
        )),
        Kind::Result => Ok(".result".into()),
        Kind::Int(n) if expr.ty == Ty::I64 => Ok(format!(".lit (BitVec.ofInt 64 ({n}))")),
        Kind::Bool(value) => Ok(format!(".lit {}", u8::from(*value))),
        Kind::Neg(v) => Ok(format!(".bin (.arith .sub) (.lit 0) ({})", reflect(v)?)),
        Kind::Not(v) => Ok(format!(".bin (.cmp .eq) (.lit 0) ({})", reflect(v)?)),
        Kind::Binary(Op::And, a, b) => Ok(format!(
            ".choose ({}) ({}) (.lit 0)",
            reflect(a)?,
            reflect(b)?
        )),
        Kind::Binary(Op::Or, a, b) => Ok(format!(
            ".choose ({}) (.lit 1) ({})",
            reflect(a)?,
            reflect(b)?
        )),
        Kind::Binary(op, a, b) => {
            let name = match op {
                Op::Add => "arith .add",
                Op::Sub => "arith .sub",
                Op::Mul => "arith .mul",
                Op::Div => "div .quot",
                Op::Rem => "div .rem",
                Op::Shl => "shift .left",
                Op::Shr => "shift .right",
                Op::BitAnd => "logic .band",
                Op::BitOr => "logic .bor",
                Op::BitXor => "logic .bxor",
                Op::Lt => "cmp .lt",
                Op::Le => "cmp .le",
                Op::Eq => "cmp .eq",
                Op::Ne => "cmp .ne",
                Op::Gt => "cmp .gt",
                Op::Ge => "cmp .ge",
                _ => return Err(Diagnostic::new(expr.pos, "unsupported certified operation")),
            };
            Ok(format!(
                ".bin (.{name}) ({}) ({})",
                reflect(a)?,
                reflect(b)?
            ))
        }
        _ => Err(Diagnostic::new(
            expr.pos,
            "unsupported certified expression",
        )),
    }
}

fn encode_block(body: &[Stmt], bytes: &mut Vec<u8>) -> Result<(), Diagnostic> {
    match body {
        [Stmt::Return(v)] => encode(v, bytes),
        [Stmt::Assert(c), rest @ ..] => select(
            c,
            |out| encode_block(rest, out),
            |out| {
                out.extend([0x0f, 0x0b]);
                Ok(())
            },
            bytes,
        ),
        [Stmt::If(c, yes, no), rest @ ..] => select(
            c,
            |out| encode_block(&yes.stmts, out),
            |out| encode_block(otherwise(no, rest)?, out),
            bytes,
        ),
        _ => Err(Diagnostic::tool("unsupported certified function body")),
    }
}

fn encode_predicates(list: &[Expr], bytes: &mut Vec<u8>) -> Result<(), Diagnostic> {
    for e in list {
        encode(e, bytes)?;
        bytes.extend([0x48, 0x85, 0xc0, 0x75, 0x02, 0x0f, 0x0b]); // test rax, rax; jnz +2; ud2
    }
    Ok(())
}

fn encode(expr: &Expr, bytes: &mut Vec<u8>) -> Result<(), Diagnostic> {
    match &expr.kind {
        Kind::Local(id) => {
            let reg = [7, 6, 2, 1, 8, 9][*id];
            bytes.extend([
                if reg >= 8 { 0x4c } else { 0x48 },
                0x89,
                0xc0 | (reg & 7) << 3,
            ]);
        }
        Kind::Result => bytes.extend([0x4c, 0x89, 0xd0]),
        Kind::Int(n) if expr.ty == Ty::I64 => immediate(*n, bytes),
        Kind::Bool(value) => immediate(i64::from(*value), bytes),
        Kind::Neg(v) | Kind::Not(v) => {
            immediate(0, bytes);
            binary(if v.ty == Ty::I64 { Op::Sub } else { Op::Eq }, v, bytes)?;
        }
        Kind::Binary(Op::And, a, b) => select(
            a,
            |out| encode(b, out),
            |out| {
                immediate(0, out);
                Ok(())
            },
            bytes,
        )?,
        Kind::Binary(Op::Or, a, b) => select(
            a,
            |out| {
                immediate(1, out);
                Ok(())
            },
            |out| encode(b, out),
            bytes,
        )?,
        Kind::Binary(op, a, b) => {
            encode(a, bytes)?;
            binary(*op, b, bytes)?;
        }
        _ => {
            return Err(Diagnostic::new(
                expr.pos,
                "unsupported certified expression",
            ));
        }
    }
    Ok(())
}

fn select(
    condition: &Expr,
    yes: impl FnOnce(&mut Vec<u8>) -> Result<(), Diagnostic>,
    no: impl FnOnce(&mut Vec<u8>) -> Result<(), Diagnostic>,
    bytes: &mut Vec<u8>,
) -> Result<(), Diagnostic> {
    fn patch(bytes: &mut [u8], next: usize) -> Result<(), Diagnostic> {
        let displacement = i32::try_from(bytes.len() - next)
            .map_err(|_| Diagnostic::tool("certified branch too large"))?;
        bytes[next - 4..next].copy_from_slice(&displacement.to_le_bytes());
        Ok(())
    }
    encode(condition, bytes)?;
    bytes.extend([0x48, 0x85, 0xc0, 0x0f, 0x84, 0, 0, 0, 0]); // test rax, rax; jz else
    let first = bytes.len();
    yes(bytes)?;
    bytes.extend([0xe9, 0, 0, 0, 0]); // jmp end
    let second = bytes.len();
    patch(bytes, first)?;
    no(bytes)?;
    patch(bytes, second)
}

fn immediate(n: i64, bytes: &mut Vec<u8>) {
    bytes.extend([0x48, 0xb8]);
    bytes.extend(n.to_le_bytes());
}

fn binary(op: Op, b: &Expr, bytes: &mut Vec<u8>) -> Result<(), Diagnostic> {
    bytes.push(0x50);
    encode(b, bytes)?;
    bytes.extend([0x49, 0x89, 0xc3, 0x58]); // mov r11, rax; pop rax
    match op {
        Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => {
            let cmov = match op {
                Op::Eq => 0x44,
                Op::Ne => 0x45,
                Op::Lt => 0x4c,
                Op::Ge => 0x4d,
                Op::Le => 0x4e,
                Op::Gt => 0x4f,
                _ => unreachable!(),
            };
            bytes.extend([0x4c, 0x39, 0xd8]); // cmp rax, r11
            immediate(0, bytes);
            bytes.extend([0x41, 0xbb, 1, 0, 0, 0]); // mov r11d, 1
            bytes.extend([0x49, 0x0f, cmov, 0xc3]);
            return Ok(());
        }
        Op::Div | Op::Rem => {
            bytes.extend([0x52, 0x48, 0x99, 0x49, 0xf7, 0xfb]); // push rdx; cqo; idiv r11
            if op == Op::Rem {
                bytes.extend([0x48, 0x89, 0xd0]); // mov rax, rdx
            }
            bytes.push(0x5a);
            return Ok(());
        }
        Op::Shl | Op::Shr => {
            bytes.extend([0x49, 0x83, 0xfb, 64, 0x72, 2, 0x0f, 0x0b]); // cmp r11,64; jb +2; ud2
            bytes.extend([0x51, 0x4c, 0x89, 0xd9]); // push rcx; mov rcx,r11
            bytes.extend([0x48, 0xd3, if op == Op::Shl { 0xe0 } else { 0xf8 }, 0x59]);
            return Ok(());
        }
        Op::BitAnd | Op::BitOr | Op::BitXor => {
            let opcode = match op {
                Op::BitAnd => 0x21,
                Op::BitOr => 0x09,
                _ => 0x31,
            };
            bytes.extend([0x4c, opcode, 0xd8]);
            return Ok(());
        }
        Op::Add => bytes.extend([0x4c, 0x01, 0xd8]),
        Op::Sub => bytes.extend([0x4c, 0x29, 0xd8]),
        Op::Mul => bytes.extend([0x49, 0x0f, 0xaf, 0xc3]),
        _ => return Err(Diagnostic::new(b.pos, "unsupported certified operation")),
    }
    bytes.extend([0x71, 0x02, 0x0f, 0x0b]); // jno +2; ud2
    Ok(())
}
