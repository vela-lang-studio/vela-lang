//! Resolve builtins against the argument types without creating a second argument list.
use super::{Borrow, Builtin, Diagnostic, Expr, Integer, Kind, Ty, check_arity};

pub(super) fn call(
    module: &str,
    name: &str,
    pos: usize,
    args: Vec<Expr>,
) -> Result<Expr, Diagnostic> {
    use crate::ir::{FileOp, HostOp, ProcessMode};
    use Builtin::*;
    use Ty::*;
    // Invalid receivers still get the ordinary arity or expected-vector diagnostic.
    let receiver = args.first().map(|e| e.ty);
    let item = receiver.and_then(Ty::vector_item).unwrap_or(Integer::I64);
    let read = VectorRef(Borrow {
        item,
        exclusive: false,
    });
    let write = VectorRef(Borrow {
        item,
        exclusive: true,
    });
    let bytes = VectorRef(Borrow {
        item: Integer::U8,
        exclusive: false,
    });
    let buffer = VectorRef(Borrow {
        item: Integer::U8,
        exclusive: true,
    });
    let printable = if receiver == Some(Str) { Str } else { Ty::I64 };
    let (op, params, ty): (Builtin, &[Ty], Ty) = match (module, name) {
        ("vec", "len") => (VecLen, &[read], Ty::I64),
        ("vec", "get") => (VecGet, &[read, Ty::I64], Int(item)),
        ("vec", "set") => (VecSet, &[write, Ty::I64, Int(item)], Unit),
        ("vec", "push") => (VecPush, &[write, Int(item)], Unit),
        ("vec", "pop") => (VecPop, &[write], Int(item)),
        ("io", "print") => (Print, &[printable], Unit),
        ("io", "println") => (Println, &[printable], Unit),
        ("text", "len") => (TextLen, &[Str], Ty::I64),
        ("text", "byte") => (TextByte, &[Str, Ty::I64], Ty::I64),
        ("process", "write_stderr") => (Host(HostOp::WriteStderr), &[bytes], Bool),
        ("process", "image") => (Host(HostOp::ProcessImage), &[buffer], Bool),
        ("process", "run" | "run_quiet" | "run_image" | "run_files") => (
            Host(HostOp::ProcessRun(match name {
                "run_image" => ProcessMode::Image,
                "run_files" => ProcessMode::Files,
                "run_quiet" => ProcessMode::Quiet,
                _ => ProcessMode::Path,
            })),
            &[bytes, bytes, buffer],
            Ty::I64,
        ),
        ("fs", "lock") => (Host(HostOp::File(FileOp::Lock)), &[bytes, Bool], Bool),
        ("fs", "unlock") => (Host(HostOp::File(FileOp::Unlock)), &[], Bool),
        ("fs", "cwd") => (Host(HostOp::File(FileOp::CurrentDir)), &[buffer], Bool),
        ("fs", "mkdir") => (Host(HostOp::File(FileOp::CreateDir)), &[bytes], Bool),
        ("fs", "private_dir") => (Host(HostOp::File(FileOp::PrivateDir)), &[bytes], Bool),
        ("fs", "replace") => (
            Host(HostOp::File(FileOp::ReplaceFile)),
            &[bytes, bytes, bytes],
            Bool,
        ),
        ("fs", "create") => (
            Host(HostOp::File(FileOp::CreateFile)),
            &[bytes, bytes, Bool],
            Bool,
        ),
        ("fs", "publish") => (
            Host(HostOp::File(FileOp::PublishFile)),
            &[bytes, bytes, Bool],
            Bool,
        ),
        ("fs", "list") => (Host(HostOp::File(FileOp::ListDir)), &[bytes, buffer], Bool),
        ("fs", "same_file") => (Host(HostOp::File(FileOp::SameFile)), &[bytes, bytes], Bool),
        ("fs", "read") => (Host(HostOp::File(FileOp::ReadFile)), &[bytes, buffer], Bool),
        ("fs", "read_private") => (
            Host(HostOp::File(FileOp::ReadPrivate)),
            &[bytes, buffer],
            Bool,
        ),
        ("env", "count") => (Host(HostOp::ArgCount), &[], Ty::I64),
        ("env", "arg") => (Host(HostOp::Arg), &[Ty::I64], Vector(Integer::U8)),
        ("env", "var") => (Host(HostOp::EnvVar), &[bytes, buffer], Bool),
        ("io", "read") => (Read, &[], Ty::I64),
        ("io", "write") => (Write, &[Ty::I64], Unit),
        ("io", "write_err") => (WriteErr, &[Ty::I64], Bool),
        _ => {
            return Err(Diagnostic::new(
                pos,
                format!("unknown function '{module}::{name}'"),
            ));
        }
    };
    check_arity(pos, Some(module), name, params.len(), args.len())?;
    for (arg, &param) in args.iter().zip(params) {
        arg.require(param)?;
    }
    Ok(Expr {
        kind: Kind::Builtin(op, args),
        ty,
        pos,
    })
}
