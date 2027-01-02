use crate::{Diagnostic, ir::Ty};

#[derive(Clone, Copy)]
pub(super) struct Token<'s> {
    pub text: &'s str,
    pub pos: usize,
}

impl Token<'_> {
    pub fn is_number(self) -> bool {
        self.text.starts_with(|c: char| c.is_ascii_digit())
    }

    pub fn integer(self, negative: bool, ty: Ty) -> Result<i64, Diagnostic> {
        let (digits, base) = if let Some(s) = self.text.strip_prefix("0x") {
            (s, 16)
        } else if let Some(s) = self.text.strip_prefix("0b") {
            (s, 2)
        } else {
            (self.text, 10)
        };
        let invalid = || Diagnostic::new(self.pos, "invalid integer literal");
        let overflow = || {
            Diagnostic::new(
                self.pos,
                format!("integer literal outside {} range", ty.name()),
            )
        };
        let mut value = 0u64;
        for group in digits.split('_') {
            if group.is_empty() {
                return Err(invalid());
            }
            for c in group.chars() {
                let digit = u64::from(c.to_digit(base).ok_or_else(invalid)?);
                value = value
                    .checked_mul(u64::from(base))
                    .and_then(|n| n.checked_add(digit))
                    .ok_or_else(overflow)?;
            }
        }
        let n = if negative {
            -i128::from(value)
        } else {
            i128::from(value)
        };
        if !(ty.min()..=ty.max()).contains(&n) {
            return Err(overflow());
        }
        Ok(n as i64)
    }
}

fn string_length(source: &str, pos: usize) -> Result<usize, Diagnostic> {
    let mut chars = source.char_indices().skip(1);
    while let Some((i, ch)) = chars.next() {
        match ch {
            '"' => return Ok(i + 1),
            '\\' => {
                if chars.next().is_none() {
                    break;
                }
            }
            '\r' | '\n' => break,
            _ => {}
        }
    }
    Err(Diagnostic::new(pos, "unterminated string literal"))
}

pub(super) fn unescape(token: Token) -> Result<String, Diagnostic> {
    let mut output = String::new();
    let mut chars = token.text[1..token.text.len() - 1].char_indices();
    while let Some((i, ch)) = chars.next() {
        if ch != '\\' {
            output.push(ch);
            continue;
        }
        output.push(match chars.next().map(|(_, c)| c) {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('0') => '\0',
            Some(c @ ('\\' | '"')) => c,
            _ => return Err(Diagnostic::new(token.pos + 1 + i, "unknown string escape")),
        });
    }
    Ok(output)
}

pub(super) fn lex(mut source: &str, base: usize) -> Result<Vec<Token<'_>>, Diagnostic> {
    let size = source.len();
    let mut tokens = Vec::new();
    loop {
        source = source.trim_start();
        if source.starts_with("//") {
            source = source.split_once('\n').map_or("", |(_, rest)| rest);
            continue;
        }
        let pos = base + (size - source.len());
        let Some(first) = source.chars().next() else {
            tokens.push(Token { text: "", pos });
            return Ok(tokens);
        };
        let len = if first == '"' {
            string_length(source, pos)?
        } else if first.is_ascii_alphanumeric() || first == '_' {
            source
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count()
        } else if matches!(
            source.get(..2),
            Some("::" | ".." | "->" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "<<" | ">>")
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
