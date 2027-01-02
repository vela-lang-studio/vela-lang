use crate::{Diagnostic, NativeTarget, Program, ir::*};
use std::fmt::Write;

mod buffers;
mod records;

fn c_type(program: &Program, ty: Ty) -> std::borrow::Cow<'_, str> {
    match ty {
        Ty::Record(id) => return program.records[id].c_type(id).into(),
        Ty::Array(a) => return format!("struct xeno_rt_{}_{}", a.element().name(), a.count).into(),
        Ty::Unit => "void",
        Ty::I8 => "int8_t",
        Ty::U8 => "uint8_t",
        Ty::I16 => "int16_t",
        Ty::U16 => "uint16_t",
        Ty::I32 => "int32_t",
        Ty::U32 => "uint32_t",
        Ty::I64 => "int64_t",
        Ty::U64 => "uint64_t",
        Ty::Bool => "_Bool",
        Ty::Vector(_) => "xeno_rt_vec",
        Ty::Str => "xeno_rt_str",
        Ty::Slice(s) if s.exclusive => "struct xeno_rt_mut_slice",
        Ty::Slice(_) => "struct xeno_rt_slice",
        Ty::VectorRef(b) if b.exclusive => "xeno_rt_vec *",
        Ty::VectorRef(_) => "const xeno_rt_vec *",
    }
    .into()
}

fn symbol(id: usize, function: &Function) -> String {
    if function.abi == Abi::Xeno {
        format!("xeno_rt_f{id}")
    } else {
        function.name.clone()
    }
}

fn signature(program: &Program, id: usize, function: &Function) -> String {
    let linkage = if function.abi == Abi::Xeno {
        "static "
    } else {
        ""
    };
    let mut sig = format!(
        "{linkage}{} {}(",
        c_type(program, function.ret),
        symbol(id, function)
    );
    if function.params == 0 {
        sig.push_str("void");
    }
    for (index, param) in function.locals[..function.params].iter().enumerate() {
        if index > 0 {
            sig.push_str(", ");
        }
        if function.abi != Abi::Xeno
            && let Ty::Slice(slice) = param.ty
        {
            let item = c_type(program, Ty::Int(slice.item));
            let qual = if slice.exclusive { "" } else { "const " };
            write!(
                sig,
                "{qual}{item} *xeno_rt_p{index}, size_t xeno_rt_n{index}"
            )
            .unwrap();
        } else {
            write!(sig, "{} xeno_rt_v{index}", c_type(program, param.ty)).unwrap();
        }
    }
    sig.push(')');
    sig
}

impl Program {
    pub fn object_target(&self) -> NativeTarget {
        if self.main.is_some() {
            NativeTarget::ApplicationObject
        } else {
            NativeTarget::Object
        }
    }

    fn c_buffers(&self) -> bool {
        self.functions.iter().any(|f| {
            f.abi != Abi::Xeno
                && f.locals[..f.params]
                    .iter()
                    .any(|p| matches!(p.ty, Ty::Slice(_)))
        })
    }

    pub fn c_header(&self) -> String {
        let mut header = String::from("#include <stdint.h>\n");
        let records = self.records.iter().any(|r| r.c_abi);
        if records || self.c_buffers() {
            header.push_str("#include <stddef.h>\n");
        }
        if records {
            self.declare_records(&mut header, true);
        }
        for (id, function) in self.functions.iter().enumerate() {
            if function.abi != Abi::Xeno {
                writeln!(header, "{};", signature(self, id, function)).unwrap();
            }
        }
        header
    }

    pub fn emit_c(&self, target: NativeTarget) -> Result<String, Diagnostic> {
        for f in &self.functions {
            if target == NativeTarget::Freestanding
                && f.locals
                    .iter()
                    .map(|v| v.ty)
                    .chain([f.ret])
                    .any(|ty| ty.is_owner() || ty.is_vector_borrow())
            {
                return Err(Diagnostic::new(
                    f.pos,
                    "freestanding objects cannot use vectors or vector borrows",
                ));
            }
        }
        let executable = target.has_main();
        if !executable && !self.functions.iter().any(|f| f.abi == Abi::ExportC) {
            return Err(Diagnostic::new(
                self.root_base,
                "an object requires at least one exported C function",
            ));
        }
        let mut out = String::new();
        let mut runtime = HostRuntime::default();
        if target == NativeTarget::Freestanding {
            if let Some(import) = self.first_c_import() {
                return Err(Diagnostic::new(
                    import.pos,
                    "freestanding objects cannot use C imports",
                ));
            }
            out.push_str("#define xeno_rt_freestanding 1\n");
        }
        out.push_str(include_str!("runtime.h"));
        let after_runtime = out.len();
        if self.c_buffers() {
            out.push_str(include_str!("buffers.h"));
        }
        if target == NativeTarget::Freestanding
            && (!self.records.is_empty() || !self.arrays.is_empty())
        {
            out.push_str(include_str!("record_copy.h"));
        }
        self.declare_records(&mut out, false);
        for (id, function) in self.functions.iter().enumerate() {
            writeln!(out, "{};", signature(self, id, function)).unwrap();
        }
        for (id, function) in self.functions.iter().enumerate() {
            if function.abi == Abi::ImportC {
                continue;
            }
            writeln!(out, "\n{} {{", signature(self, id, function)).unwrap();
            let mut emitter = Emitter {
                program: self,
                function,
                target,
                out: &mut out,
                runtime: &mut runtime,
                next: 0,
                depth: 1,
            };
            emitter.function()?;
            out.push_str("}\n");
        }
        if executable {
            let id = self.entry()?;
            if runtime.process {
                out.insert_str(after_runtime, include_str!("process.h"));
                out.push_str("\nint main(int argc, char **argv, char **envp) {\n    xeno_rt_environment = envp;\n");
            } else {
                out.push_str("\nint main(int argc, char **argv) {\n");
            }
            out.push_str("    xeno_rt_args(argc, argv);\n");
            if self.functions[id].ret == Ty::I64 {
                writeln!(out, "    xeno_rt_print_i64(xeno_rt_f{id}(), 1, 0);").unwrap();
            } else {
                writeln!(out, "    xeno_rt_f{id}();").unwrap();
            }
            out.push_str("    if (fflush(stdout) == EOF) xeno_rt_fail(0, \"output error\");\n    return 0;\n}\n");
        }
        if runtime.files {
            out.insert_str(0, "#define xeno_rt_files 1\n");
        }
        Ok(out)
    }
}

#[derive(Default)]
struct HostRuntime {
    files: bool,
    process: bool,
}

struct Emitter<'a> {
    program: &'a Program,
    function: &'a Function,
    target: NativeTarget,
    out: &'a mut String,
    runtime: &'a mut HostRuntime,
    next: usize,
    depth: usize,
}

impl Emitter<'_> {
    fn line(&mut self, text: impl std::fmt::Display) {
        writeln!(self.out, "{:width$}{text}", "", width = self.depth * 4).unwrap();
    }

    fn temp(&mut self) -> String {
        self.next += 1;
        format!("xeno_rt_t{}", self.next)
    }

    fn function(&mut self) -> Result<(), Diagnostic> {
        let function = self.function;
        if function.abi == Abi::ExportC {
            self.bind_buffers();
        }
        // A return can jump past a nested declaration. Start every owner slot empty.
        for (id, local) in function.locals.iter().enumerate().skip(function.params) {
            if local.ty.is_owner() {
                self.line(format_args!("xeno_rt_vec xeno_rt_v{id} = {{0}};"));
            }
        }
        if function.ret != Ty::Unit {
            self.line(format_args!(
                "{} xeno_rt_result;",
                c_type(self.program, function.ret)
            ));
        }
        for cond in &function.requires {
            self.check(cond, "precondition")?;
        }
        for (slot, expr) in function.entry_values() {
            self.declare_value(slot, expr)?;
        }
        self.block(&function.body)?;
        // One epilogue checks the postconditions for every return, including early exits.
        self.line("xeno_rt_return: ;");
        for (id, local) in function.locals.iter().enumerate().rev() {
            if local.ty.is_owner() {
                self.line(format_args!("xeno_rt_drop(&xeno_rt_v{id});"));
            }
        }
        for cond in &function.ensures {
            self.check(cond, "postcondition")?;
        }
        self.line(if function.ret == Ty::Unit {
            "return;"
        } else {
            "return xeno_rt_result;"
        });
        Ok(())
    }

    fn check(&mut self, cond: &Expr, label: &str) -> Result<(), Diagnostic> {
        let test = self.expr(cond)?;
        self.line(format_args!(
            "if (!{test}) xeno_rt_fail({}, \"{label} failed\");",
            cond.pos
        ));
        Ok(())
    }

    fn declare_value(&mut self, id: usize, expr: &Expr) -> Result<(), Diagnostic> {
        let value = self.expr(expr)?;
        self.line(format_args!(
            "{} xeno_rt_v{id} = {value};",
            c_type(self.program, expr.ty)
        ));
        Ok(())
    }

    fn block(&mut self, block: &Block) -> Result<(), Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(id, expr) if expr.ty.is_owner() => {
                    let value = self.expr(expr)?;
                    self.line(format_args!("xeno_rt_v{id} = {value};"));
                }
                Stmt::Let(id, expr) => self.declare_value(*id, expr)?,
                Stmt::Update(id, root, path, value) => {
                    let mut ty = *root;
                    let mut target = format!("xeno_rt_v{id}");
                    for &index in &path.indices {
                        let record = self.program.record(ty);
                        write!(target, ".{}", record.c_field(index)).unwrap();
                        ty = record.fields[index].ty;
                    }
                    if let Some(e) = &path.element {
                        if let Ty::Array(array) = e.container {
                            let index = self.array_index(&e.index, e.pos, array)?;
                            if path.indices.is_empty() {
                                target.push_str(".items");
                            }
                            write!(target, "[{index}]").unwrap();
                        } else {
                            target = self.slice_slot(&target, &e.index, e.pos, value.ty, true)?;
                        }
                    }
                    let new = self.expr(value)?;
                    self.assign_field(&target, value.ty, &new);
                }
                Stmt::Assign(id, expr) => {
                    let value = self.expr(expr)?;
                    if expr.ty.is_owner() {
                        self.line(format_args!("xeno_rt_drop(&xeno_rt_v{id});"));
                    }
                    self.line(format_args!("xeno_rt_v{id} = {value};"));
                }
                Stmt::Assert(cond) => self.check(cond, "assertion")?,
                Stmt::While(cond, invariants, body) => {
                    self.line("for (;;) {");
                    self.depth += 1;
                    for invariant in invariants {
                        self.check(invariant, "loop invariant")?;
                    }
                    let test = self.expr(cond)?;
                    self.line(format_args!("if (!{test}) break;"));
                    self.block(body)?;
                    self.depth -= 1;
                    self.line("}");
                }
                Stmt::If(cond, yes, no) => {
                    let test = self.expr(cond)?;
                    self.line(format_args!("if ({test}) {{"));
                    self.depth += 1;
                    self.block(yes)?;
                    self.depth -= 1;
                    if !no.stmts.is_empty() {
                        self.line("} else {");
                        self.depth += 1;
                        self.block(no)?;
                        self.depth -= 1;
                    }
                    self.line("}");
                }
                Stmt::Return(expr) => {
                    if expr.ty != Ty::Unit {
                        let value = self.expr(expr)?;
                        self.line(format_args!("xeno_rt_result = {value};"));
                    }
                    self.line("goto xeno_rt_return;");
                }
                Stmt::Eval(expr) => {
                    self.expr(expr)?;
                }
            }
        }
        if !block.returns {
            for id in block.owned_vectors() {
                self.line(format_args!("xeno_rt_drop(&xeno_rt_v{id});"));
            }
        }
        Ok(())
    }

    // A C call does not sequence its arguments. Emit each effect as a statement.
    fn arguments(&mut self, args: &[Expr]) -> Result<Vec<String>, Diagnostic> {
        args.iter()
            .enumerate()
            .map(|(i, arg)| {
                let value = self.expr(arg)?;
                if arg.snapshot_argument(&args[i + 1..]) {
                    let snapshot = self.temp();
                    self.line(format_args!(
                        "{} {snapshot} = {value};",
                        c_type(self.program, arg.ty)
                    ));
                    Ok(snapshot)
                } else {
                    Ok(value)
                }
            })
            .collect()
    }

    fn call(&mut self, name: &str, args: &[String], ty: Ty) -> String {
        let args = args.join(", ");
        if ty == Ty::Unit {
            self.line(format_args!("{name}({args});"));
            String::new()
        } else {
            let value = self.temp();
            self.line(format_args!(
                "{} {value} = {name}({args});",
                c_type(self.program, ty)
            ));
            value
        }
    }

    fn builtin(&mut self, op: Builtin, args: &[Expr], expr: &Expr) -> Result<String, Diagnostic> {
        if self.target == NativeTarget::Freestanding
            && !matches!(op, Builtin::TextLen | Builtin::TextByte)
        {
            return Err(Diagnostic::new(
                expr.pos,
                "freestanding objects cannot use host IO",
            ));
        }
        let mut values = self.arguments(args)?;
        let name = match op {
            Builtin::VecNew => return Ok("(xeno_rt_vec){0}".into()),
            Builtin::VecLen => return Ok(self.call("xeno_rt_vec_len", &values, expr.ty)),
            Builtin::VecGet => "xeno_rt_vec_get",
            Builtin::VecSet => "xeno_rt_vec_set",
            Builtin::VecPop => "xeno_rt_vec_pop",
            Builtin::VecPush => "xeno_rt_vec_push",
            Builtin::TextLen => return Ok(format!("({}).len", values[0])),
            Builtin::TextByte => "xeno_rt_text_byte",
            Builtin::Host(_) if !self.target.has_main() => {
                return Err(Diagnostic::new(
                    expr.pos,
                    "host operations require an executable",
                ));
            }
            Builtin::Host(HostOp::WriteStderr) => {
                self.runtime.process = true;
                "xeno_rt_process_write_stderr"
            }
            Builtin::Host(HostOp::ProcessImage) => {
                self.runtime.process = true;
                "xeno_rt_process_image"
            }
            Builtin::Host(HostOp::ProcessRun(mode)) => {
                self.runtime.process = true;
                match mode {
                    ProcessMode::Path => "xeno_rt_process_run",
                    ProcessMode::Quiet => "xeno_rt_process_run_quiet",
                    ProcessMode::Image => "xeno_rt_process_run_image",
                    ProcessMode::Files => "xeno_rt_process_run_files",
                }
            }
            Builtin::Host(HostOp::File(op)) => {
                self.runtime.files = true;
                match op {
                    FileOp::CurrentDir => "xeno_rt_fs_cwd",
                    FileOp::CreateDir => "xeno_rt_fs_mkdir",
                    FileOp::PrivateDir => "xeno_rt_fs_private_dir",
                    FileOp::ReplaceFile => "xeno_rt_fs_replace",
                    FileOp::CreateFile => "xeno_rt_fs_create",
                    FileOp::PublishFile => "xeno_rt_fs_publish",
                    FileOp::SameFile => "xeno_rt_fs_same_file",
                    FileOp::ListDir => "xeno_rt_fs_list",
                    FileOp::ReadFile => "xeno_rt_fs_read",
                    FileOp::ReadPrivate => "xeno_rt_fs_read_private",
                    FileOp::Lock => "xeno_rt_fs_lock",
                    FileOp::Unlock => "xeno_rt_fs_unlock",
                }
            }
            Builtin::Host(HostOp::ArgCount) => "xeno_rt_arg_count",
            Builtin::Host(HostOp::Arg) => "xeno_rt_arg",
            Builtin::Host(HostOp::EnvVar) => "xeno_rt_env_var",
            Builtin::Read => "xeno_rt_read",
            Builtin::Write => "xeno_rt_write",
            Builtin::WriteErr => "xeno_rt_write_err",
            Builtin::Print | Builtin::Println => {
                values.push(u8::from(op == Builtin::Println).to_string());
                if args[0].ty == Ty::Str {
                    "xeno_rt_print_str"
                } else {
                    "xeno_rt_print_i64"
                }
            }
        };
        values.push(expr.pos.to_string());
        if matches!(
            op,
            Builtin::VecGet | Builtin::VecSet | Builtin::VecPop | Builtin::VecPush
        ) && let Some(arg) = args.first()
            && arg.ty.sequence_element() != Ty::I64
        {
            let item = arg.ty.sequence_element();
            return Ok(self.call(&format!("{name}_{item}"), &values, expr.ty));
        }
        Ok(self.call(name, &values, expr.ty))
    }

    fn expr(&mut self, expr: &Expr) -> Result<String, Diagnostic> {
        Ok(match &expr.kind {
            Kind::Array(elements) => self.array(expr.ty.array(), elements)?,
            Kind::View(view) => self.view(view, expr.ty, expr.pos)?,
            Kind::Length(base) => {
                if matches!(base.ty, Ty::Slice(_)) {
                    let v = self.expr(base)?;
                    format!("({v}).len")
                } else {
                    self.array_items(base)?;
                    format!("INT64_C({})", base.ty.array().count)
                }
            }
            Kind::Index(base, index) if matches!(base.ty, Ty::Slice(_)) => {
                let value = self.expr(base)?;
                let place = self.slice_slot(&value, index, expr.pos, expr.ty, false)?;
                let ty = c_type(self.program, expr.ty);
                let result = self.temp();
                self.line(format_args!("{ty} {result} = {place};"));
                result
            }
            Kind::Index(base, index) => {
                let value = self.array_items(base)?;
                let i = self.array_index(index, expr.pos, base.ty.array())?;
                let result = self.temp();
                self.line(format_args!(
                    "{} {result} = {value}[{i}];",
                    c_type(self.program, expr.ty)
                ));
                result
            }
            Kind::Record(fields) => {
                let record = self.program.record(expr.ty);
                let result = self.temp();
                self.line(format_args!("{} {result};", c_type(self.program, expr.ty)));
                for (index, field) in fields {
                    let value = self.expr(field)?;
                    let member = format!("{result}.{}", record.c_field(*index));
                    self.assign_field(&member, field.ty, &value);
                }
                result
            }
            Kind::Field(base, index) => {
                let value = self.expr(base)?;
                let member = format!("{value}.{}", self.program.record(base.ty).c_field(*index));
                self.read_field(member, expr.ty)
            }
            Kind::Result if expr.ty.is_vector_borrow() => "&xeno_rt_result".into(),
            Kind::Result => "xeno_rt_result".into(),
            Kind::Builtin(op, args) => self.builtin(*op, args, expr)?,
            Kind::Str(text) => {
                // Three-digit octal escapes preserve the exact bytes regardless of the C source encoding.
                let mut value = String::from("(xeno_rt_str){(const unsigned char *)\"");
                for byte in text.bytes() {
                    write!(value, "\\{byte:03o}").unwrap();
                }
                write!(value, "\", {}}}", text.len()).unwrap();
                value
            }
            Kind::Borrow(id) if self.function.locals[*id].ty.is_owner() => {
                format!("&xeno_rt_v{id}")
            }
            Kind::Borrow(id) => format!("xeno_rt_v{id}"),
            Kind::Cast(inner) => {
                let input = self.expr(inner)?;
                // Addition with zero checks representability in the destination type.
                self.checked("add", &input, "0", expr.ty, expr.pos)
            }
            Kind::Int(n) if expr.ty == Ty::U64 => format!("UINT64_C({})", *n as u64),
            Kind::Int(i64::MIN) => "INT64_MIN".into(),
            Kind::Int(n) => format!("INT64_C({n})"),
            Kind::Bool(b) => u8::from(*b).to_string(),
            Kind::Local(id) if expr.ty.is_owner() => {
                self.call("xeno_rt_take", &[format!("&xeno_rt_v{id}")], expr.ty)
            }
            Kind::Local(id) => format!("xeno_rt_v{id}"),
            Kind::Call(id, args) => {
                let callee = &self.program.functions[*id];
                let name = symbol(*id, callee);
                let mut values = self.arguments(args)?;
                if callee.abi != Abi::Xeno {
                    for (arg, value) in args.iter().zip(&mut values) {
                        if matches!(arg.ty, Ty::Slice(_)) {
                            *value = format!("({value}).data, (size_t)({value}).len");
                        }
                    }
                }
                self.call(&name, &values, expr.ty)
            }
            Kind::Neg(inner) => {
                let input = self.expr(inner)?;
                self.checked("sub", "INT64_C(0)", &input, expr.ty, expr.pos)
            }
            Kind::Not(inner) => {
                let input = self.expr(inner)?;
                let value = self.temp();
                self.line(format_args!("_Bool {value} = !{input};"));
                value
            }
            Kind::Binary(op, left, right) => self.binary(*op, left, right, expr.pos)?,
            Kind::Unit => String::new(),
        })
    }

    fn binary(
        &mut self,
        op: Op,
        left: &Expr,
        right: &Expr,
        pos: usize,
    ) -> Result<String, Diagnostic> {
        let a = self.expr(left)?;
        let operation = match op {
            Op::And | Op::Or => {
                let value = self.temp();
                let guard = if op == Op::Or { "!" } else { "" };
                self.line(format_args!("_Bool {value} = {a};"));
                self.line(format_args!("if ({guard}{value}) {{"));
                self.depth += 1;
                let b = self.expr(right)?;
                self.line(format_args!("{value} = {b};"));
                self.depth -= 1;
                self.line("}");
                return Ok(value);
            }
            Op::Add => "add",
            Op::Sub => "sub",
            Op::Mul => "mul",
            Op::Div => "/",
            Op::Rem => "%",
            Op::BitAnd => "&",
            Op::BitOr => "|",
            Op::BitXor => "^",
            Op::Shl => "<<",
            Op::Shr => ">>",
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
        };
        let b = self.expr(right)?;
        if matches!(op, Op::Add | Op::Sub | Op::Mul) {
            return Ok(self.checked(operation, &a, &b, left.ty, pos));
        }
        let value = self.temp();
        let ty = c_type(self.program, left.ty);
        if matches!(op, Op::Shl | Op::Shr) {
            let count = self.temp();
            let bits = left.ty.bits();
            self.line(format_args!("uint64_t {count} = (uint64_t){b};"));
            self.line(format_args!(
                "if ({count} >= {bits}) xeno_rt_fail({pos}, \"shift count out of range\");"
            ));
            if !left.ty.signed() {
                self.line(format_args!(
                    "{ty} {value} = (uint64_t){a} {operation} {count};"
                ));
            } else if op == Op::Shl {
                self.line(format_args!(
                    "{ty} {value} = xeno_rt_signed_shl({a}, {count}, {bits});"
                ));
            } else {
                self.line(format_args!(
                    "{ty} {value} = xeno_rt_signed_shr({a}, {count});"
                ));
            }
        } else if matches!(op, Op::Div | Op::Rem) {
            let divisor = self.temp();
            self.line(format_args!("{ty} {divisor} = {b};"));
            self.line(format_args!(
                "if ({divisor} == 0) xeno_rt_fail({pos}, \"division by zero\");"
            ));
            if left.ty.signed() {
                let bits = left.ty.bits();
                self.line(format_args!(
                    "if ({a} == INT{bits}_MIN && {divisor} == -1) xeno_rt_fail({pos}, \"integer overflow\");"
                ));
            }
            // For nonnegative operands fitting u32, both signed i64 operations have
            // exactly the unsigned 32-bit result. Keep constant divisors visible to C.
            if left.ty != Ty::I64 || matches!(right.kind, Kind::Int(_)) {
                self.line(format_args!("{ty} {value} = {a} {operation} {divisor};"));
            } else {
                self.line(format_args!(
                    "int64_t {value} = ((uint64_t){a} | (uint64_t){divisor}) <= UINT32_MAX ? (uint32_t){a} {operation} (uint32_t){divisor} : {a} {operation} {divisor};"
                ));
            }
        } else if matches!(op, Op::BitAnd | Op::BitOr | Op::BitXor) {
            self.line(format_args!("{ty} {value} = {a} {operation} {b};"));
        } else {
            self.line(format_args!("_Bool {value} = {a} {operation} {b};"));
        }
        Ok(value)
    }

    fn checked(&mut self, op: &str, a: &str, b: &str, ty: Ty, pos: usize) -> String {
        let value = self.temp();
        self.line(format_args!("{} {value};", c_type(self.program, ty)));
        self.line(format_args!("if (__builtin_{op}_overflow({a}, {b}, &{value})) xeno_rt_fail({pos}, \"integer overflow\");"));
        value
    }
}
