use super::{Body, I32, I64, ValType, builtins, vector, wasm};
use crate::{Diagnostic, Program, ir::*};

pub(super) struct TypeIds {
    pub records: Vec<Option<u32>>,
    pub slice: Option<u32>,
}

impl TypeIds {
    pub fn value(&self, ty: Ty) -> ValType {
        match ty {
            Ty::Record(id) => ValType::Ref(wasm::RefType {
                nullable: true,
                heap_type: wasm::HeapType::Concrete(self.records[id].expect("live struct")),
            }),
            Ty::Bool => I32,
            Ty::Array(_) => vector::BUFFER_TYPE,
            Ty::Slice(_) => ValType::Ref(wasm::RefType {
                nullable: true,
                heap_type: wasm::HeapType::Concrete(self.slice.expect("live slice")),
            }),
            Ty::I8
            | Ty::U8
            | Ty::I16
            | Ty::U16
            | Ty::I32
            | Ty::U32
            | Ty::I64
            | Ty::U64
            | Ty::Str => I64,
            Ty::Vector | Ty::Shared | Ty::Exclusive => vector::VECTOR_TYPE,
            Ty::Unit => unreachable!("unit has no Wasm value"),
        }
    }
}

// Imported functions precede every Vela function in the Wasm index space.
#[derive(Default)]
struct Usage {
    read: bool,
    write: bool,
    decimal: bool,
    arrays: bool,
    slices: bool,
    records: Vec<bool>,
}

impl Usage {
    fn ty(&mut self, ty: Ty) {
        match ty {
            Ty::Record(id) => self.records[id] = true,
            Ty::Array(_) => self.arrays = true,
            Ty::Slice(_) => self.slices = true,
            _ => {}
        }
    }

    fn fields(&mut self, records: &[Record]) {
        // By-value fields always refer to earlier declarations.
        for (id, record) in records.iter().enumerate().rev() {
            if self.records[id] {
                for field in &record.fields {
                    self.ty(field.ty);
                }
            }
        }
    }

    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(_, value)
                | Stmt::Assign(_, value)
                | Stmt::Return(value)
                | Stmt::Assert(value)
                | Stmt::Eval(value) => self.expr(value),
                Stmt::Update(_, ty, path, value) => {
                    self.ty(*ty);
                    if let Some(e) = &path.element {
                        self.expr(&e.index);
                    }
                    self.expr(value);
                }
                Stmt::If(condition, yes, no) => {
                    self.expr(condition);
                    self.block(yes);
                    self.block(no);
                }
                Stmt::While(condition, invariants, body) => {
                    self.expr(condition);
                    for invariant in invariants {
                        self.expr(invariant);
                    }
                    self.block(body);
                }
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        self.ty(expr.ty);
        match &expr.kind {
            Kind::Builtin(_, args) | Kind::Call(_, args) | Kind::Array(args) => {
                match expr.kind {
                    Kind::Builtin(Builtin::Read, _) => self.read = true,
                    Kind::Builtin(Builtin::Write, _) => self.write = true,
                    Kind::Builtin(Builtin::Print | Builtin::Println, _) => {
                        self.write = true;
                        self.decimal |= args[0].ty == Ty::I64;
                    }
                    _ => {}
                }
                for arg in args {
                    self.expr(arg);
                }
            }
            Kind::Record(fields) => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            Kind::Index(left, right) | Kind::Binary(_, left, right) => {
                self.expr(left);
                self.expr(right);
            }
            Kind::View(view) => {
                for operand in view.operands() {
                    self.expr(operand);
                }
            }
            Kind::Length(arg)
            | Kind::Field(arg, _)
            | Kind::Cast(arg)
            | Kind::Neg(arg)
            | Kind::Not(arg) => self.expr(arg),
            _ => {}
        }
    }
}

fn uses_vectors(f: &Function) -> bool {
    f.ret == Ty::Vector
        || f.locals
            .iter()
            .any(|l| l.ty == Ty::Vector || l.ty.is_vector_borrow())
}

impl Program {
    /// Encode a checked module, including libraries without a main function.
    pub fn emit_wasm(&self) -> Result<Vec<u8>, Diagnostic> {
        self.require_vela_abi()?;
        let mut types = wasm::TypeSection::new();
        let mut functions = wasm::FunctionSection::new();
        let mut exports = wasm::ExportSection::new();
        let mut code = wasm::CodeSection::new();
        let mut errors = Vec::new();
        let mut strings: Option<Vec<u8>> = None;

        let mut used = Usage {
            records: vec![false; self.records.len()],
            ..Usage::default()
        };
        for f in &self.functions {
            used.ty(f.ret);
            for local in &f.locals {
                used.ty(local.ty);
            }
            for clause in f.requires.iter().chain(&f.captures).chain(&f.ensures) {
                used.expr(clause);
            }
            used.block(&f.body);
        }
        used.fields(&self.records);
        let vectors = self.functions.iter().any(uses_vectors);
        if used.arrays || used.slices || vectors {
            vector::declare(&mut types, vectors);
        }
        let mut ids = TypeIds {
            records: vec![None; self.records.len()],
            slice: used.slices.then(|| super::slices::declare(&mut types)),
        };
        super::records::declare(&mut types, &self.records, used.records, &mut ids)?;
        let value_type = |ty| ids.value(ty);
        let mut imports = wasm::ImportSection::new();
        if used.read {
            imports.import("vela", "read", wasm::EntityType::Function(types.len()));
            types.ty().function([], [I32]);
        }
        let write_id = imports.len();
        if used.write {
            imports.import("vela", "write", wasm::EntityType::Function(types.len()));
            types.ty().function([I32], []);
        }

        let decimal_id = imports.len() + self.functions.len() as u32;
        for (id, f) in self.functions.iter().enumerate() {
            if f.params > 1_000 {
                return Err(Diagnostic::new(
                    f.pos,
                    format!("Wasm function '{}' exceeds 1000 parameters", f.name),
                ));
            }
            functions.function(types.len());
            let params = &f.locals[..f.params];
            let result = (f.ret != Ty::Unit).then(|| value_type(f.ret));
            types
                .ty()
                .function(params.iter().map(|p| value_type(p.ty)), result);
            if self.exported.contains(&id)
                && (f.ret.is_integer() || matches!(f.ret, Ty::Unit | Ty::Bool))
                && params.iter().all(|p| p.ty.is_integer() || p.ty == Ty::Bool)
            {
                exports.export(&f.name, wasm::ExportKind::Func, imports.len() + id as u32);
            }
            let refs = uses_vectors(f).then_some([vector::VECTOR_TYPE, vector::BUFFER_TYPE]);
            let result_local = result.filter(|_| !f.ensures.is_empty());
            let locals = f.locals[f.params..]
                .iter()
                .map(|l| value_type(l.ty))
                .chain([I64; 3])
                .chain(result_local)
                .chain(refs.into_iter().flatten());
            let temp = f.locals.len() as u32;
            let mut body = Body {
                code: Vec::new(),
                locals: super::locals::Locals::new(f.params, locals.collect()),
                records: &self.records,
                ids: &ids,
                temp,
                result_temp: temp + 3,
                vector_temp: temp + 3 + u32::from(result_local.is_some()),
                first_function: imports.len(),
                write_id,
                decimal_id,
                errors: &mut errors,
                strings: &mut strings,
            };
            body.generate(f, result)?;
            if f.params + body.locals.types.len() > 50_000 {
                return Err(Diagnostic::new(
                    f.pos,
                    format!(
                        "Wasm function '{}' exceeds 50000 locals including parameters",
                        f.name
                    ),
                ));
            }
            let mut function = wasm::Function::new_with_locals_types(body.locals.types);
            function.raw(body.code);
            code.function(&function);
        }
        if used.decimal {
            functions.function(types.len());
            types.ty().function([I64], []);
            code.function(&builtins::decimal_printer(write_id, decimal_id));
        }
        let mut module = wasm::Module::new();
        module.section(&types).section(&imports).section(&functions);
        if let Some(bytes) = &strings {
            let mut memories = wasm::MemorySection::new();
            let pages = (bytes.len() as u64).div_ceil(65536);
            memories.memory(wasm::MemoryType {
                minimum: pages,
                maximum: Some(pages),
                memory64: false,
                shared: false,
                page_size_log2: None,
            });
            module.section(&memories);
        }
        if !errors.is_empty() || !imports.is_empty() {
            let mut globals = wasm::GlobalSection::new();
            globals.global(
                wasm::GlobalType {
                    val_type: I64,
                    mutable: true,
                    shared: false,
                },
                &wasm::ConstExpr::i64_const(0),
            );
            module.section(&globals);
            exports.export("vela.fault", wasm::ExportKind::Global, 0);
            module.section(&wasm::CustomSection {
                name: "vela.errors".into(),
                data: errors.join("\0").into_bytes().into(),
            });
        }
        module.section(&exports).section(&code);
        if let Some(bytes) = strings {
            let mut data = wasm::DataSection::new();
            data.active(0, &wasm::ConstExpr::i32_const(0), bytes);
            module.section(&data);
        }
        Ok(module.finish())
    }
}
