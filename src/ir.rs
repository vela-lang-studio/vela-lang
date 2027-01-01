use crate::Diagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Vector,
    Shared,
    Exclusive,
    Str,
    Unit,
    I64,
    Bool,
}

impl Ty {
    pub fn is_borrow(self) -> bool {
        matches!(self, Self::Shared | Self::Exclusive)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Vector => "Vec<i64>",
            Self::Shared => "&Vec<i64>",
            Self::Exclusive => "&mut Vec<i64>",
            Self::Str => "str",
            Self::Unit => "()",
            Self::I64 => "i64",
            Self::Bool => "bool",
        }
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
    pub fn require(&self, ty: Ty) -> Result<(), Diagnostic> {
        if self.ty != ty && !(self.ty == Ty::Exclusive && ty == Ty::Shared) {
            return Err(Diagnostic::new(
                self.pos,
                format!("expected {}, found {}", ty.name(), self.ty.name()),
            ));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum Kind {
    Str(std::sync::Arc<str>),
    Result,
    Unit,
    Local(usize),
    Borrow(usize),
    Call(usize, Vec<Expr>),
    Builtin(Builtin, Vec<Expr>),
    Int(i64),
    Bool(bool),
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
        let (operand, result) = match self {
            Eq | Ne if left.ty == Bool => (Bool, Bool),
            Eq | Ne => (I64, Bool),
            Lt | Le | Gt | Ge => (I64, Bool),
            And | Or => (Bool, Bool),
            Add | Sub | Mul | Div | Rem | BitAnd | BitXor | BitOr | Shl | Shr => (I64, I64),
        };
        left.require(operand)?;
        right.require(operand)?;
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
    pub(crate) fn require_vela_abi(&self) -> Result<(), Diagnostic> {
        if let Some(f) = self.functions.iter().find(|f| f.abi != Abi::Vela) {
            return Err(Diagnostic::new(
                f.pos,
                "C ABI requires --release or --emit obj",
            ));
        }
        Ok(())
    }

    pub(crate) fn first_c_import(&self) -> Option<&Function> {
        self.functions.iter().find(|f| f.abi == Abi::ImportC)
    }

    pub fn has_c_imports(&self) -> bool {
        self.first_c_import().is_some()
    }
}

#[derive(Debug)]
pub struct Function {
    pub abi: Abi,
    pub name: String,
    pub pos: usize,
    pub params: usize,
    pub ret: Ty,
    pub locals: Vec<Local>,
    pub requires: Vec<Expr>,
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
            ("vec", "len") => (VecLen, &[Shared], I64),
            ("vec", "get") => (VecGet, &[Shared, I64], I64),
            ("vec", "set") => (VecSet, &[Exclusive, I64, I64], Unit),
            ("vec", "push") => (VecPush, &[Exclusive, I64], Unit),
            ("vec", "pop") => (VecPop, &[Exclusive], I64),
            ("io", "print" | "println") => {
                let ty = if args.first().is_some_and(|expr| expr.ty == Str) {
                    &[Str]
                } else {
                    &[I64]
                };
                (if name == "print" { Print } else { Println }, ty, Unit)
            }
            ("text", "len") => (TextLen, &[Str], I64),
            ("text", "byte") => (TextByte, &[Str, I64], I64),
            ("io", "read") => (Read, &[], I64),
            ("io", "write") => (Write, &[I64], Unit),

            _ => return None,
        })
    }
}

impl Function {
    pub(crate) fn call_targets(&mut self, visit: &mut impl FnMut(&mut usize)) {
        for clause in self.requires.iter_mut().chain(&mut self.ensures) {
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
            Kind::Call(_, args) | Kind::Builtin(_, args) => {
                for arg in args {
                    arg.call_targets(visit);
                }
                if let Kind::Call(id, _) = &mut self.kind {
                    visit(id);
                }
            }
            Kind::Neg(arg) | Kind::Not(arg) => arg.call_targets(visit),
            Kind::Binary(_, lhs, rhs) => {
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
