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
    if function.abi != Abi::ExportC
        || function.ret != Ty::I64
        || function.params > 6
        || !function.requires.is_empty()
        || !function.ensures.is_empty()
        || proof.is_some()
    {
        return Err(unsupported());
    }
    let [Stmt::Return(body)] = &function.body.stmts[..] else {
        return Err(unsupported());
    };
    let Kind::Local(id) = body.kind else {
        return Err(unsupported());
    };
    let reg = [7, 6, 2, 1, 8, 9][id];
    let code = [
        if reg >= 8 { 0x4c } else { 0x48 },
        0x89,
        0xc0 | (reg & 7) << 3,
        0xc3,
    ];

    let object = elf::object(source, &function.name, &code);
    let bytes = supplied.unwrap_or(&object);
    if bytes != object {
        return Err(Diagnostic::tool(
            "certified object mismatch: source or ELF bytes changed",
        ));
    }
    let text = &bytes[elf::TEXT..elf::TEXT + code.len()];
    program.verify()?;
    let arg = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"][id];
    let lean = format!(
        "{}\ndef body : Expr := .arg .{arg}\ndef text : List Nat := {text:?}\n\ntheorem object_correct : Preserves body text := translation body text (by rfl)\n\nend Vela\n#print axioms Vela.object_correct\n",
        include_str!("../proof/Compiler.lean")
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
    if !output.status.success() || !clean {
        return Err(Diagnostic::tool(format!(
            "Lean certificate rejected: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}
