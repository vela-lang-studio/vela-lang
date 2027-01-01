#[derive(Debug)]
pub struct Expr {
    pub kind: Kind,
    pub pos: usize,
}

#[derive(Debug)]
pub enum Kind {
    Int(i64),
    Neg(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Op {
    pub fn parse(op: &str) -> Option<(Self, u8)> {
        use Op::*;
        Some(match op {
            "+" => (Add, 5),
            "-" => (Sub, 5),
            "*" => (Mul, 6),
            "/" => (Div, 6),
            "%" => (Rem, 6),
            _ => return None,
        })
    }
}
