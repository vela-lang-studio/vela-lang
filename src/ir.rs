use crate::Diagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Unit,
    I64,
    Bool,
}

impl Ty {
    pub fn name(self) -> &'static str {
        match self {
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
        if self.ty != ty {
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
    Result,
    Unit,
    Local(usize),
    Call(usize, Vec<Expr>),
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
            "+" => (Add, 5),
            "-" => (Sub, 5),
            "*" => (Mul, 6),
            "/" => (Div, 6),
            "%" => (Rem, 6),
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
            Add | Sub | Mul | Div | Rem => (I64, I64),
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
