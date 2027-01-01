use super::{Diagnostic, Program};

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
    for part in ["fn", "main", "(", ")", "->", "i64", "{"] {
        parser.expect(part)?;
    }
    let value = parser.peek();
    let body = value
        .text
        .parse()
        .map_err(|_| Diagnostic::new(value.pos, "expected i64 literal"))?;
    parser.at += 1;
    parser.expect("}")?;
    parser.expect("")?;
    Ok(Program { body })
}
