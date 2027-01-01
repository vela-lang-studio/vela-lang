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
        } else if source.starts_with("->") {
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
        } else if self.eat("-") {
            let kind = if self.eat("9223372036854775808") {
                Kind::Int(i64::MIN)
            } else {
                Kind::Neg(Box::new(self.expr(7)?))
            };
            Expr { kind, pos }
        } else {
            let n = first
                .text
                .parse()
                .map_err(|_| Diagnostic::new(pos, "expected i64 literal"))?;
            self.at += 1;
            Expr {
                kind: Kind::Int(n),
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
                kind: Kind::Binary(op, Box::new(lhs), Box::new(rhs)),
                pos,
            };
        }
        Ok(lhs)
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
    for part in ["fn", "main", "(", ")", "->", "i64", "{", "return"] {
        parser.expect(part)?;
    }
    let body = parser.expr(0)?;
    parser.expect(";")?;
    parser.expect("}")?;
    parser.expect("")?;
    Ok(Program { body })
}
