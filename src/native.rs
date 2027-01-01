use crate::{Diagnostic, Program, ir::*};
use std::fmt::Write;

mod build;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTarget {
    Executable,
    Object,
    Freestanding,
}

fn c_type(ty: Ty) -> &'static str {
    match ty {
        Ty::Unit => "void",
        Ty::I64 => "int64_t",
        Ty::Bool => "_Bool",
        Ty::Vector => "vela_rt_vec",
        Ty::Str => "vela_rt_str",
        Ty::Shared => "const vela_rt_vec *",
        Ty::Exclusive => "vela_rt_vec *",
    }
}

fn symbol(id: usize, function: &Function) -> String {
    if function.abi == Abi::Vela {
        format!("vela_rt_f{id}")
    } else {
        function.name.clone()
    }
}

fn signature(id: usize, function: &Function) -> String {
    let linkage = if function.abi == Abi::Vela {
        "static "
    } else {
        ""
    };
    let mut sig = format!(
        "{linkage}{} {}(",
        c_type(function.ret),
        symbol(id, function)
    );
    if function.params == 0 {
        sig.push_str("void");
    }
    for (index, param) in function.locals[..function.params].iter().enumerate() {
        if index > 0 {
            sig.push_str(", ");
        }
        write!(sig, "{} vela_rt_v{index}", c_type(param.ty)).unwrap();
    }
    sig.push(')');
    sig
}

impl Program {
    pub fn c_header(&self) -> String {
        let mut header = String::from("#include <stdint.h>\n");
        for (id, function) in self.functions.iter().enumerate() {
            if function.abi != Abi::Vela {
                writeln!(header, "{};", signature(id, function)).unwrap();
            }
        }
        header
    }

    pub fn emit_c(&self, target: NativeTarget) -> Result<String, Diagnostic> {
        for f in &self.functions {
            if f.locals
                .iter()
                .map(|v| v.ty)
                .chain([f.ret])
                .any(|ty| !matches!(ty, Ty::I64 | Ty::Bool | Ty::Unit))
            {
                return Err(Diagnostic::new(
                    f.pos,
                    "unsupported type in scalar native program",
                ));
            }
        }
        if target != NativeTarget::Executable
            && !self.functions.iter().any(|f| f.abi == Abi::ExportC)
        {
            return Err(Diagnostic::new(
                0,
                "an object requires at least one exported C function",
            ));
        }
        let mut out = String::from("#include <stdint.h>\n");
        if target == NativeTarget::Freestanding {
            if let Some(import) = self.first_c_import() {
                return Err(Diagnostic::new(
                    import.pos,
                    "freestanding objects cannot use C imports",
                ));
            }
            out.push_str("#define vela_rt_fail(offset, reason) __builtin_trap()\n");
        } else {
            out.push_str(
                r#"#include <stdio.h>
#include <stdlib.h>
static _Noreturn void vela_rt_fail(size_t offset, const char *reason) {
    fprintf(stderr, "vela: byte %zu: %s\n", offset, reason);
    exit(1);
}
"#,
            );
        }
        for (id, function) in self.functions.iter().enumerate() {
            writeln!(out, "{};", signature(id, function)).unwrap();
        }
        for (id, function) in self.functions.iter().enumerate() {
            if function.abi == Abi::ImportC {
                continue;
            }
            writeln!(out, "\n{} {{", signature(id, function)).unwrap();
            let mut emitter = Emitter {
                program: self,
                out: &mut out,
                next: 0,
                depth: 1,
            };
            emitter.function(function)?;
            out.push_str("}\n");
        }
        if target == NativeTarget::Executable {
            let id = self.entry()?;
            out.push_str("\nint main(void) {\n");
            if self.functions[id].ret == Ty::I64 {
                writeln!(out, "    printf(\"%lld\\n\", (long long)vela_rt_f{id}());").unwrap();
            } else {
                writeln!(out, "    vela_rt_f{id}();").unwrap();
            }
            out.push_str("    return 0;\n}\n");
        }
        Ok(out)
    }
}

struct Emitter<'a> {
    program: &'a Program,
    out: &'a mut String,
    next: usize,
    depth: usize,
}

impl Emitter<'_> {
    fn line(&mut self, text: impl std::fmt::Display) {
        writeln!(self.out, "{:width$}{text}", "", width = self.depth * 4).unwrap();
    }

    fn temp(&mut self) -> String {
        self.next += 1;
        format!("vela_rt_t{}", self.next)
    }

    fn function(&mut self, function: &Function) -> Result<(), Diagnostic> {
        if function.ret != Ty::Unit {
            self.line(format_args!("{} vela_rt_result;", c_type(function.ret)));
        }
        for cond in &function.requires {
            self.check(cond, "precondition")?;
        }
        self.block(&function.body)?;
        // One epilogue checks the postconditions for every return, including early exits.
        self.line("vela_rt_return: ;");
        for cond in &function.ensures {
            self.check(cond, "postcondition")?;
        }
        self.line(if function.ret == Ty::Unit {
            "return;"
        } else {
            "return vela_rt_result;"
        });
        Ok(())
    }

    fn check(&mut self, cond: &Expr, label: &str) -> Result<(), Diagnostic> {
        let test = self.expr(cond)?;
        self.line(format_args!(
            "if (!{test}) vela_rt_fail({}, \"{label} failed\");",
            cond.pos
        ));
        Ok(())
    }

    fn block(&mut self, block: &Block) -> Result<(), Diagnostic> {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(id, expr) => {
                    let value = self.expr(expr)?;
                    self.line(format_args!("{} vela_rt_v{id} = {value};", c_type(expr.ty)));
                }
                Stmt::Assign(id, expr) => {
                    let value = self.expr(expr)?;
                    self.line(format_args!("vela_rt_v{id} = {value};"));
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
                        self.line(format_args!("vela_rt_result = {value};"));
                    }
                    self.line("goto vela_rt_return;");
                }
                Stmt::Eval(expr) => {
                    self.expr(expr)?;
                }
            }
        }
        Ok(())
    }

    // A C call does not sequence its arguments. Emit each effect as a statement.
    fn expr(&mut self, expr: &Expr) -> Result<String, Diagnostic> {
        Ok(match &expr.kind {
            Kind::Result => "vela_rt_result".into(),
            Kind::Str(_) | Kind::Borrow(_) | Kind::Builtin(_, _) => {
                return Err(Diagnostic::new(
                    expr.pos,
                    "unsupported native standard library operation",
                ));
            }
            Kind::Int(i64::MIN) => "INT64_MIN".into(),
            Kind::Int(n) => format!("INT64_C({n})"),
            Kind::Bool(b) => u8::from(*b).to_string(),
            Kind::Local(id) => format!("vela_rt_v{id}"),
            Kind::Call(id, args) => {
                let name = symbol(*id, &self.program.functions[*id]);
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.expr(arg)?);
                }
                let args = values.join(", ");
                if expr.ty == Ty::Unit {
                    self.line(format_args!("{name}({args});"));
                    String::new()
                } else {
                    let value = self.temp();
                    self.line(format_args!(
                        "{} {value} = {name}({args});",
                        c_type(expr.ty)
                    ));
                    value
                }
            }
            Kind::Neg(inner) => {
                let input = self.expr(inner)?;
                self.checked("sub", "INT64_C(0)", &input, expr.pos)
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
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
        };
        let b = self.expr(right)?;
        if matches!(op, Op::Add | Op::Sub | Op::Mul) {
            return Ok(self.checked(operation, &a, &b, pos));
        }
        let value = self.temp();
        if matches!(op, Op::Div | Op::Rem) {
            let divisor = self.temp();
            self.line(format_args!("int64_t {divisor} = {b};"));
            self.line(format_args!(
                "if ({divisor} == 0) vela_rt_fail({pos}, \"division by zero\");"
            ));
            self.line(format_args!(
                "if ({a} == INT64_MIN && {divisor} == -1) vela_rt_fail({pos}, \"integer overflow\");"
            ));
            self.line(format_args!("int64_t {value} = {a} {operation} {divisor};"));
        } else {
            self.line(format_args!("_Bool {value} = {a} {operation} {b};"));
        }
        Ok(value)
    }

    fn checked(&mut self, op: &str, a: &str, b: &str, pos: usize) -> String {
        let value = self.temp();
        self.line(format_args!("int64_t {value};"));
        self.line(format_args!("if (__builtin_{op}_overflow({a}, {b}, &{value})) vela_rt_fail({pos}, \"integer overflow\");"));
        value
    }
}
