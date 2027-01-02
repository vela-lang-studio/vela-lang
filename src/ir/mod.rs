//! Types, expressions and the shared checked program.
mod types;
mod walk;

use crate::Diagnostic;
pub use types::{Array, Borrow, Integer, Ty};

#[derive(Debug)]
pub struct Program {
    pub(crate) arrays: std::collections::BTreeSet<Array>,
    pub(crate) records: Vec<Record>,
    pub(crate) functions: Vec<Function>,
    pub(crate) root_base: usize,
    pub(crate) main: Option<usize>,
    pub(crate) exported: std::ops::Range<usize>,
}

/// A linker may see declarations whose checked bodies are cached outside the IR.
/// It cannot use execution or proof APIs, which require a complete Program.
#[derive(Clone, Copy)]
pub(crate) struct LinkInput<'a> {
    pub functions: &'a [Function],
    records: &'a [Record],
    root_base: usize,
    main: Option<usize>,
}

impl Program {
    pub(crate) fn link_input(&self) -> LinkInput<'_> {
        LinkInput {
            functions: &self.functions,
            records: &self.records,
            root_base: self.root_base,
            main: self.main,
        }
    }

    pub(crate) fn entry(&self) -> Result<usize, Diagnostic> {
        self.link_input().entry()
    }

    pub(crate) fn record(&self, ty: Ty) -> &Record {
        self.link_input().record(ty)
    }

    pub(crate) fn first_c_import(&self) -> Option<&Function> {
        self.link_input().first_c_import()
    }

    pub fn has_c_imports(&self) -> bool {
        self.first_c_import().is_some()
    }
}

impl LinkInput<'_> {
    pub(crate) fn entry(&self) -> Result<usize, Diagnostic> {
        self.main
            .ok_or_else(|| Diagnostic::new(self.root_base, "missing main function"))
    }
}

pub(crate) struct Group {
    pub range: std::ops::Range<usize>,
    pub imports: Vec<usize>,
}

#[derive(Debug)]
pub struct Record {
    pub package: Option<String>,
    pub name: String,
    pub public: bool,
    pub c_abi: bool,
    pub depth: u32,
    pub fields: Vec<Field>,
    pub size: u32,
    pub align: u32,
}

#[derive(Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub offset: u32,
    pub size: u32,
}

// A field path always begins at an initialized local. The physical byte range
// and logical projections are computed together during type checking.
#[derive(Debug, Default)]
pub struct FieldPath {
    pub indices: Vec<usize>,
    pub element: Option<Box<Element>>,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug)]
pub struct Element {
    pub container: Ty,
    pub index: Expr,
    pub pos: usize,
}

impl Record {
    pub fn field(&self, name: &str, pos: usize) -> Result<usize, Diagnostic> {
        self.fields
            .iter()
            .position(|field| field.name == name)
            .ok_or_else(|| Diagnostic::new(pos, format!("unknown field '{}.{}'", self.name, name)))
    }
}

#[derive(Debug, Default)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub returns: bool,
    // Only function and loop bodies may carry a verification-only measure.
    pub decreases: Option<Box<Expr>>,
}

impl Block {
    pub fn owned_vectors(&self) -> impl Iterator<Item = usize> + '_ {
        self.stmts.iter().filter_map(|stmt| match stmt {
            Stmt::Let(id, expr) if expr.ty.is_owner() => Some(*id),
            _ => None,
        })
    }
}

#[derive(Debug)]
pub enum Stmt {
    Eval(Expr),
    Let(usize, Expr),
    Assign(usize, Expr),
    Update(usize, Ty, FieldPath, Expr),
    While(Expr, Vec<Expr>, Block),
    Assert(Expr),
    Return(Expr),
    If(Expr, Block, Block),
}

#[derive(Debug)]
pub struct Expr {
    pub kind: Kind,
    pub ty: Ty,
    pub pos: usize,
}

impl Expr {
    // Array places consist of a binding followed by zero or more field selections.
    pub fn owner(&self) -> Option<usize> {
        match &self.kind {
            Kind::Local(id) | Kind::Borrow(id) => Some(*id),
            Kind::Field(base, _) => base.owner(),
            Kind::View(view) => view.base.owner(),
            _ => None,
        }
    }

    // Direct ELF passes aggregates by address and C does not sequence arguments.
    // Preserve this value only if a subsequent expression can write the same owner.
    pub fn snapshot_argument(&self, later: &[Expr]) -> bool {
        if !self.ty.is_aggregate() || later.is_empty() {
            return false;
        }
        let Some(owner) = self.owner() else {
            return false;
        };
        later.iter().any(|arg| {
            let mut writes = false;
            arg.walk(&mut |e| {
                writes |= e.ty.is_exclusive() && e.owner() == Some(owner);
            });
            writes
        })
    }

    // Visit possible effects, including short-circuit operands and view bounds.
    pub fn walk(&self, visit: &mut impl FnMut(&Expr)) {
        visit(self);
        match &self.kind {
            Kind::Call(_, args) | Kind::Builtin(_, args) | Kind::Array(args) => {
                for arg in args {
                    arg.walk(visit);
                }
            }
            Kind::Record(fields) => {
                for (_, value) in fields {
                    value.walk(visit);
                }
            }
            Kind::View(view) => {
                for operand in view.operands() {
                    operand.walk(visit);
                }
            }
            Kind::Index(left, right) | Kind::Binary(_, left, right) => {
                left.walk(visit);
                right.walk(visit);
            }
            Kind::Length(arg)
            | Kind::Field(arg, _)
            | Kind::Cast(arg)
            | Kind::Neg(arg)
            | Kind::Not(arg) => arg.walk(visit),
            Kind::Int(_)
            | Kind::Bool(_)
            | Kind::Local(_)
            | Kind::Unit
            | Kind::Str(_)
            | Kind::Result
            | Kind::Borrow(_) => {}
        }
    }

    pub fn require(&self, ty: Ty) -> Result<(), Diagnostic> {
        let shared = matches!((self.ty, ty),
            (Ty::VectorRef(from), Ty::VectorRef(to)) if from.item == to.item && !to.exclusive
        );
        if self.ty != ty && !shared {
            return Err(Diagnostic::new(
                self.pos,
                format!("expected {ty}, found {}", self.ty),
            ));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct View {
    pub base: Expr,
    pub start: Option<Expr>,
    pub end: Option<Expr>,
}

impl View {
    pub fn place(&self) -> (usize, Ty, Vec<usize>) {
        let mut fields = Vec::new();
        let mut e = &self.base;
        while let Kind::Field(base, field) = &e.kind {
            fields.push(*field);
            e = base;
        }
        fields.reverse();
        (e.owner().expect("slice owner"), e.ty, fields)
    }

    pub fn operands(&self) -> impl Iterator<Item = &Expr> {
        std::iter::once(&self.base)
            .chain(&self.start)
            .chain(&self.end)
    }

    pub fn item(&self) -> Ty {
        match self.base.ty {
            Ty::Array(a) => a.element(),
            ty => ty.sequence_element(),
        }
    }

    // Arrays and other slices already satisfy the maximum extent.
    pub fn limit(&self) -> Option<i64> {
        self.base
            .ty
            .is_vector_borrow()
            .then(|| Array::max_count(self.item()))
    }
}

#[derive(Debug)]
pub enum Kind {
    // Indices address declaration order. Expressions stay in source order.
    Record(Vec<(usize, Expr)>),
    // A single initializer with count > 1 is evaluated once.
    Array(Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Length(Box<Expr>),
    View(Box<View>),
    Field(Box<Expr>, usize),
    Str(std::sync::Arc<str>),
    Result,
    Unit,
    Local(usize),
    Borrow(usize),
    Call(usize, Vec<Expr>),
    Builtin(Builtin, Vec<Expr>),
    // A u64 literal keeps its full bit pattern in the same slot as signed values.
    Int(i64),
    Bool(bool),
    Cast(Box<Expr>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitAnd,
    BitXor,
    BitOr,
    Shl,
    Shr,
    And,
    Or,
}

impl Op {
    pub fn parse(op: &str) -> Option<(Self, u8)> {
        use Op::*;
        Some(match op {
            "||" => (Or, 1),
            "&&" => (And, 2),
            "==" => (Eq, 3),
            "!=" => (Ne, 3),
            "<" => (Lt, 4),
            "<=" => (Le, 4),
            ">" => (Gt, 4),
            ">=" => (Ge, 4),
            "|" => (BitOr, 5),
            "^" => (BitXor, 6),
            "&" => (BitAnd, 7),
            "<<" => (Shl, 8),
            ">>" => (Shr, 8),
            "+" => (Add, 9),
            "-" => (Sub, 9),
            "*" => (Mul, 10),
            "/" => (Div, 10),
            "%" => (Rem, 10),
            _ => return None,
        })
    }

    pub fn check(self, left: &Expr, right: &Expr) -> Result<Ty, Diagnostic> {
        use Op::*;
        use Ty::*;
        let integer = if left.ty.is_integer() {
            left.ty
        } else {
            Ty::I64
        };
        let (operand, result) = match self {
            Eq | Ne if left.ty == Bool => (Bool, Bool),
            Eq | Ne | Lt | Le | Gt | Ge => (integer, Bool),
            And | Or => (Bool, Bool),
            Add | Sub | Mul | Div | Rem | BitAnd | BitXor | BitOr | Shl | Shr => (integer, integer),
        };
        left.require(operand)?;
        right.require(if matches!(self, Shl | Shr) {
            Ty::I64
        } else {
            operand
        })?;
        Ok(result)
    }
}

#[derive(Debug)]
pub struct Local {
    pub mutable: bool,
    pub name: String,
    pub ty: Ty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Abi {
    Xeno,
    ImportC,
    ExportC,
}

impl<'a> LinkInput<'a> {
    pub(crate) fn aggregate_size(&self, ty: Ty) -> Option<u32> {
        match ty {
            Ty::Record(id) => Some(self.records[id].size),
            Ty::Array(a) => Some(a.size()),
            _ => None,
        }
    }

    pub(crate) fn record(self, ty: Ty) -> &'a Record {
        let Ty::Record(id) = ty else {
            unreachable!("expected a type-checked struct")
        };
        &self.records[id]
    }

    pub(crate) fn first_c_import(self) -> Option<&'a Function> {
        self.functions.iter().find(|f| f.abi == Abi::ImportC)
    }
}

#[derive(Debug)]
pub struct WriteRange {
    pub pos: usize,
    pub param: usize,
    pub start: Expr,
    pub end: Expr,
}

#[derive(Debug)]
pub struct Function {
    pub uses_aggregates: bool,
    pub public: bool,
    pub abi: Abi,
    pub name: String,
    pub pos: usize,
    pub params: usize,
    pub ret: Ty,
    pub locals: Vec<Local>,
    pub requires: Vec<Expr>,
    pub modifies: Vec<WriteRange>,
    // Old values occupy private local slots immediately after the parameters.
    pub captures: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOp {
    WriteStderr,
    ProcessImage,
    ProcessRun(ProcessMode),
    ArgCount,
    Arg,
    EnvVar,
    File(FileOp),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessMode {
    Path,
    Files,
    Quiet,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    Lock,
    Unlock,
    ReadFile,
    ReadPrivate,
    PrivateDir,
    ListDir,
    CreateFile,
    PublishFile,
    SameFile,
    ReplaceFile,
    CreateDir,
    CurrentDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Host(HostOp),
    VecNew,
    VecLen,
    VecGet,
    VecSet,
    VecPush,
    VecPop,
    Print,
    TextLen,
    TextByte,
    Read,
    Write,
    WriteErr,
    Println,
}

impl Function {
    pub fn entry_values(&self) -> impl Iterator<Item = (usize, &Expr)> {
        (self.params..).zip(&self.captures)
    }
}
