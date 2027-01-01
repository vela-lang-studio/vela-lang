use super::{Diagnostic, Program, ir::*};

#[derive(Clone, Copy)]
struct Token<'s> {
    text: &'s str,
    pos: usize,
}

fn lex(mut source: &str) -> Vec<Token<'_>> {
    let size = source.len();
    let mut tokens = Vec::new();
    loop {
        source = source.trim_start();
        let pos = size - source.len();
        let Some(first) = source.chars().next() else {
            tokens.push(Token { text: "", pos });
            return tokens;
        };
        let len = if first.is_ascii_alphabetic() || first == '_' {
            source
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count()
        } else if first.is_ascii_digit() {
            source.bytes().take_while(u8::is_ascii_digit).count()
        } else if matches!(
            source.get(..2),
            Some("->" | "==" | "!=" | "<=" | ">=" | "&&" | "||")
        ) {
            2
        } else {
            first.len_utf8()
        };
        tokens.push(Token {
            text: &source[..len],
            pos,
        });
        source = &source[len..];
    }
}

struct Parser<'s> {
    tokens: Vec<Token<'s>>,
    at: usize,
}

impl<'s> Parser<'s> {
    fn peek(&self) -> Token<'s> {
        self.tokens[self.at]
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.peek().text != text {
            return false;
        }
        self.at += 1;
        true
    }

    fn expr(&mut self, min: u8) -> Result<Expr, Diagnostic> {
        let first = self.peek();
        let pos = first.pos;
        let mut lhs = if self.eat("(") {
            let inner = self.expr(0)?;
            self.expect(")")?;
            inner
        } else if self.eat("-") || self.eat("!") {
            let (kind, ty) = if first.text == "-" && self.eat("9223372036854775808") {
                (Kind::Int(i64::MIN), Ty::I64)
            } else {
                let inner = Box::new(self.expr(7)?);
                if first.text == "-" {
                    inner.require(Ty::I64)?;
                    (Kind::Neg(inner), Ty::I64)
                } else {
                    inner.require(Ty::Bool)?;
                    (Kind::Not(inner), Ty::Bool)
                }
            };
            Expr { kind, ty, pos }
        } else if self.eat("true") || self.eat("false") {
            Expr {
                kind: Kind::Bool(first.text == "true"),
                ty: Ty::Bool,
                pos,
            }
        } else {
            let n = first
                .text
                .parse()
                .map_err(|_| Diagnostic::new(pos, "expected expression"))?;
            self.at += 1;
            Expr {
                kind: Kind::Int(n),
                ty: Ty::I64,
                pos,
            }
        };
        while let Some((op, precedence)) = Op::parse(self.peek().text) {
            if precedence < min {
                break;
            }
            let pos = self.peek().pos;
            self.at += 1;
            let rhs = self.expr(precedence + 1)?;
            lhs = Expr {
                ty: op.check(&lhs, &rhs)?,
                kind: Kind::Binary(op, Box::new(lhs), Box::new(rhs)),
                pos,
            };
        }
        Ok(lhs)
    }

    fn block(&mut self) -> Result<Block, Diagnostic> {
        self.expect("{")?;
        let mut block = Block::default();
        while !self.eat("}") {
            if block.returns {
                return Err(Diagnostic::new(self.peek().pos, "unreachable statement"));
            }
            let statement = if self.eat("if") {
                let condition = self.expr(0)?;
                condition.require(Ty::Bool)?;
                let yes = self.block()?;
                let no = if self.eat("else") {
                    self.block()?
                } else {
                    Block::default()
                };
                block.returns = yes.returns && no.returns;
                Stmt::If(condition, yes, no)
            } else {
                self.expect("return")?;
                let value = self.expr(0)?;
                value.require(Ty::I64)?;
                self.expect(";")?;
                block.returns = true;
                Stmt::Return(value)
            };
            block.stmts.push(statement);
        }
        Ok(block)
    }

    fn expect(&mut self, expected: &str) -> Result<(), Diagnostic> {
        let token = self.peek();
        if token.text != expected {
            return Err(Diagnostic::new(
                token.pos,
                format!("expected '{expected}', found '{}'", token.text),
            ));
        }
        self.at += 1;
        Ok(())
    }
}

pub fn program(source: &str) -> Result<Program, Diagnostic> {
    let mut parser = Parser {
        tokens: lex(source),
        at: 0,
    };
    for part in ["fn", "main", "(", ")", "->", "i64"] {
        parser.expect(part)?;
    }
    let body = parser.block()?;
    if !body.returns {
        return Err(Diagnostic::new(
            parser.peek().pos,
            "missing explicit return on some paths",
        ));
    }
    parser.expect("")?;
    Ok(Program { body })
}
