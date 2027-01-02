use crate::Diagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Record(usize),
    Vector,
    Shared,
    Exclusive,
    Str,
    Unit,
    Int(Integer),
    Array(Array),
    Slice(Slice),
    Bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Integer {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slice {
    pub item: Integer,
    pub exclusive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Array {
    pub item: Integer,
    pub count: u32,
}

impl Array {
    pub fn max_count(element: Ty) -> i64 {
        65_536 / i64::from(element.bits() / 8)
    }

    pub fn element(self) -> Ty {
        Ty::Int(self.item)
    }

    pub fn align(self) -> u32 {
        self.element().bits() / 8
    }

    pub fn size(self) -> u32 {
        self.count * self.align()
    }
}

impl Ty {
    pub const I8: Self = Self::Int(Integer::I8);
    pub const U8: Self = Self::Int(Integer::U8);
    pub const I16: Self = Self::Int(Integer::I16);
    pub const U16: Self = Self::Int(Integer::U16);
    pub const I32: Self = Self::Int(Integer::I32);
    pub const U32: Self = Self::Int(Integer::U32);
    pub const I64: Self = Self::Int(Integer::I64);
    pub const U64: Self = Self::Int(Integer::U64);

    pub fn integer(name: &str) -> Option<Self> {
        Some(match name {
            "i8" => Self::I8,
            "u8" => Self::U8,
            "i16" => Self::I16,
            "u16" => Self::U16,
            "i32" => Self::I32,
            "u32" => Self::U32,
            "i64" => Self::I64,
            "u64" => Self::U64,
            _ => return None,
        })
    }

    pub fn is_integer(self) -> bool {
        matches!(self, Self::Int(_))
    }

    pub fn is_aggregate(self) -> bool {
        matches!(self, Self::Record(_) | Self::Array(_))
    }

    pub fn array(self) -> Array {
        let Self::Array(a) = self else {
            unreachable!("expected fixed array")
        };
        a
    }

    pub fn bits(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 => 64,
            _ => unreachable!("expected integer type"),
        }
    }

    pub fn signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }

    pub fn min(self) -> i128 {
        if self.signed() {
            -(1 << (self.bits() - 1))
        } else {
            0
        }
    }

    pub fn max(self) -> i128 {
        (1 << (self.bits() - u32::from(self.signed()))) - 1
    }

    // For these casts, a set high bit changes the sign even when all 64 bits fit.
    pub fn needs_sign_check(self, source: Ty) -> bool {
        (self == Ty::U64 && source.signed()) || (source == Ty::U64 && self.signed())
    }

    pub fn is_exclusive(self) -> bool {
        matches!(
            self,
            Self::Exclusive
                | Self::Slice(Slice {
                    exclusive: true,
                    ..
                })
        )
    }

    pub fn sequence_element(self) -> Self {
        match self {
            Self::Slice(s) => Self::Int(s.item),
            Self::Vector | Self::Shared | Self::Exclusive | Self::Str => Self::I64,
            _ => unreachable!("expected a logical sequence"),
        }
    }

    pub fn is_borrow(self) -> bool {
        self.is_vector_borrow() || matches!(self, Self::Slice(_))
    }

    pub fn is_vector_borrow(self) -> bool {
        matches!(self, Self::Shared | Self::Exclusive)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Record(_) => "struct",
            Self::Array(_) => "array",
            Self::Slice(_) => "slice",
            Self::Vector => "Vec<i64>",
            Self::Shared => "&Vec<i64>",
            Self::Exclusive => "&mut Vec<i64>",
            Self::Str => "str",
            Self::Unit => "()",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::I16 => "i16",
            Self::U16 => "u16",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::I64 => "i64",
            Self::U64 => "u64",
            Self::Bool => "bool",
        }
    }
}

impl std::fmt::Display for Ty {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ty::Slice(s) => {
                let mode = if s.exclusive { "mut " } else { "" };
                write!(out, "&{mode}[{}]", Ty::Int(s.item).name())
            }
            Ty::Array(a) => write!(out, "[{}; {}]", a.element().name(), a.count),
            ty => out.write_str(ty.name()),
        }
    }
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
            Stmt::Let(id, expr) if expr.ty == Ty::Vector => Some(*id),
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
        if self.ty != ty && !(self.ty == Ty::Exclusive && ty == Ty::Shared) {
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
            Ty::Slice(s) => Ty::Int(s.item),
            _ => unreachable!("type-checked slice"),
        }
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
    Vela,
    ImportC,
    ExportC,
}

impl crate::Program {
    pub(crate) fn aggregate_size(&self, ty: Ty) -> Option<u32> {
        match ty {
            Ty::Record(id) => Some(self.records[id].size),
            Ty::Array(a) => Some(a.size()),
            _ => None,
        }
    }

    pub(crate) fn record(&self, ty: Ty) -> &Record {
        let Ty::Record(id) = ty else {
            unreachable!("expected a type-checked struct")
        };
        &self.records[id]
    }

    pub(crate) fn require_vela_abi(&self) -> Result<(), Diagnostic> {
        let Some(first) = self.functions.iter().find(|f| f.abi != Abi::Vela) else {
            return Ok(());
        };
        if let Some(import) = self.first_c_import() {
            return Err(Diagnostic::new(
                import.pos,
                "Wasm and development ELF do not support C ABI imports. Link an application with vela build --release --allow-ffi --link PATH",
            ));
        }
        Err(Diagnostic::new(
            first.pos,
            "Wasm and development ELF do not support C ABI exports. Use the interpreter for tests, vela build --emit obj for C callers or vela build --release for applications",
        ))
    }

    pub(crate) fn first_c_import(&self) -> Option<&Function> {
        self.functions.iter().find(|f| f.abi == Abi::ImportC)
    }

    pub fn has_c_imports(&self) -> bool {
        self.first_c_import().is_some()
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
pub enum Builtin {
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
    Println,
}

impl Builtin {
    pub fn lookup(module: &str, name: &str, args: &[Expr]) -> Option<(Self, &'static [Ty], Ty)> {
        use Builtin::*;
        use Ty::*;
        Some(match (module, name) {
            ("vec", "new") => (VecNew, &[], Vector),
            ("vec", "len") => (VecLen, &[Shared], Ty::I64),
            ("vec", "get") => (VecGet, &[Shared, Ty::I64], Ty::I64),
            ("vec", "set") => (VecSet, &[Exclusive, Ty::I64, Ty::I64], Unit),
            ("vec", "push") => (VecPush, &[Exclusive, Ty::I64], Unit),
            ("vec", "pop") => (VecPop, &[Exclusive], Ty::I64),
            ("io", "print" | "println") => {
                let ty = if args.first().is_some_and(|expr| expr.ty == Str) {
                    &[Str]
                } else {
                    &[Ty::I64]
                };
                (if name == "print" { Print } else { Println }, ty, Unit)
            }
            ("text", "len") => (TextLen, &[Str], Ty::I64),
            ("text", "byte") => (TextByte, &[Str, Ty::I64], Ty::I64),
            ("io", "read") => (Read, &[], Ty::I64),
            ("io", "write") => (Write, &[Ty::I64], Unit),

            _ => return None,
        })
    }
}

impl Function {
    pub fn entry_values(&self) -> impl Iterator<Item = (usize, &Expr)> {
        (self.params..).zip(&self.captures)
    }

    pub(crate) fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        for range in &mut self.modifies {
            range.start.call_targets(visit);
            range.end.call_targets(visit);
        }
        for clause in self
            .requires
            .iter_mut()
            .chain(&mut self.captures)
            .chain(&mut self.ensures)
        {
            clause.call_targets(visit);
        }
        self.body.call_targets(visit);
    }
}

impl Block {
    fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        if let Some(measure) = &mut self.decreases {
            measure.call_targets(visit);
        }
        for statement in &mut self.stmts {
            let expr = match statement {
                Stmt::Eval(e)
                | Stmt::Assert(e)
                | Stmt::Return(e)
                | Stmt::Let(_, e)
                | Stmt::Assign(_, e) => e,
                Stmt::Update(_, _, path, value) => {
                    if let Some(e) = &mut path.element {
                        e.index.call_targets(visit);
                    }
                    value
                }
                Stmt::If(test, yes, no) => {
                    yes.call_targets(visit);
                    no.call_targets(visit);
                    test
                }
                Stmt::While(test, clauses, body) => {
                    for clause in clauses {
                        clause.call_targets(visit);
                    }
                    body.call_targets(visit);
                    test
                }
            };
            expr.call_targets(visit);
        }
    }
}

impl Expr {
    fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        match &mut self.kind {
            Kind::Call(_, args) | Kind::Builtin(_, args) | Kind::Array(args) => {
                for arg in args {
                    arg.call_targets(visit);
                }
                if let Kind::Call(id, _) = &mut self.kind {
                    visit(id);
                }
            }
            Kind::Record(fields) => {
                for (_, field) in fields {
                    field.call_targets(visit);
                }
            }
            Kind::View(view) => {
                view.base.call_targets(visit);
                for arg in view.start.iter_mut().chain(&mut view.end) {
                    arg.call_targets(visit);
                }
            }
            Kind::Length(arg)
            | Kind::Field(arg, _)
            | Kind::Cast(arg)
            | Kind::Neg(arg)
            | Kind::Not(arg) => arg.call_targets(visit),
            Kind::Index(lhs, rhs) | Kind::Binary(_, lhs, rhs) => {
                lhs.call_targets(visit);
                rhs.call_targets(visit);
            }
            Kind::Int(_)
            | Kind::Bool(_)
            | Kind::Local(_)
            | Kind::Unit
            | Kind::Str(_)
            | Kind::Result
            | Kind::Borrow(_) => {}
        }
    }
}
