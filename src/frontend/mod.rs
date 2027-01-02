//! Parse, bind and check source without selecting an execution target.
mod arrays;
mod bind;
mod builtins;
mod declarations;
mod expressions;
mod lexer;
mod ownership;
mod records;
mod statements;

use crate::{Diagnostic, ir::*};
pub(crate) use bind::{Module, bind, program as compile_modules};
use lexer::{Token, lex, unescape};
use std::collections::{BTreeSet, HashMap, HashSet};

pub fn compile(source: &str) -> Result<Program, Diagnostic> {
    compile_modules([Module {
        package: None,
        library: false,
        dependencies: &[],
        source,
        base: 0,
    }])
}

fn check(program: &Program) -> Result<(), Diagnostic> {
    let mut symbols = std::collections::HashSet::new();
    for function in &program.functions {
        if function.abi != Abi::Xeno && !symbols.insert(&function.name) {
            return Err(Diagnostic::new(
                function.pos,
                format!("duplicate C symbol '{}'", function.name),
            ));
        }
        ownership::check(function)?;
    }
    Ok(())
}

pub(super) fn is_identifier(name: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "fn",
        "struct",
        "return",
        "if",
        "else",
        "true",
        "false",
        "let",
        "mut",
        "while",
        "bool",
        "str",
        "Vec",
        "pub",
        "extern",
        "requires",
        "ensures",
        "result",
        "invariant",
        "decreases",
        "assert",
    ];
    identifier_spelling(name) && !KEYWORDS.contains(&name) && Ty::integer(name).is_none()
}

pub(super) fn identifier_spelling(name: &str) -> bool {
    matches!(
        name.as_bytes().first(),
        Some(b'a'..=b'z' | b'A'..=b'Z' | b'_')
    ) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn check_arity(
    pos: usize,
    module: Option<&str>,
    name: &str,
    expected: usize,
    found: usize,
) -> Result<(), Diagnostic> {
    if expected == found {
        return Ok(());
    }
    let label = match module {
        Some(m) => format!("{m}::{name}"),
        None => name.to_owned(),
    };
    Err(Diagnostic::new(
        pos,
        format!("'{label}' expects {expected} arguments, found {found}"),
    ))
}

pub(super) fn builtin_module(name: &str) -> bool {
    matches!(
        name,
        "env" | "fs" | "process" | "io" | "vec" | "text" | "std"
    ) || crate::stdlib::reserved(name)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Code,
    Spec,
    Post,
    Entry,
}

#[derive(Default)]
struct Namespace<'s> {
    functions: HashMap<&'s str, usize>,
    records: HashMap<&'s str, usize>,
}

struct Parser<'s, 'm> {
    package: Option<&'s str>,
    mode: Mode,
    remaining: usize,
    tokens: Vec<Token<'s>>,
    at: usize,
    functions: &'m mut Vec<Function>,
    ids: Namespace<'s>,
    records: &'m mut Vec<Record>,
    arrays: &'m mut BTreeSet<Array>,
    imports: HashMap<&'s str, &'m Namespace<'s>>,
    current: usize,
    scope: HashMap<String, usize>,
}

impl<'s> Parser<'s, '_> {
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

    fn ident(&mut self) -> Result<Token<'s>, Diagnostic> {
        let token = self.peek();
        if !is_identifier(token.text) {
            return Err(Diagnostic::new(token.pos, "expected identifier"));
        }
        self.at += 1;
        Ok(token)
    }

    fn vector_item(&mut self) -> Result<Integer, Diagnostic> {
        let token = self.peek();
        let Some(Ty::Int(item)) = Ty::integer(token.text) else {
            return Err(Diagnostic::new(
                token.pos,
                "expected an integer vector element type",
            ));
        };
        self.at += 1;
        Ok(item)
    }

    fn ty(&mut self) -> Result<Ty, Diagnostic> {
        if self.eat("[") {
            let element = Ty::integer(self.peek().text).ok_or_else(|| {
                Diagnostic::new(self.peek().pos, "expected an integer array element type")
            })?;
            self.at += 1;
            self.expect(";")?;
            let ty = self.array_type(element)?;
            self.expect("]")?;
            return Ok(ty);
        }
        if matches!(self.peek().text, "Vec" | "&") {
            let borrow = if self.eat("&") {
                let exclusive = self.eat("mut");
                if self.eat("[") {
                    let Some(Ty::Int(item)) = Ty::integer(self.peek().text) else {
                        return Err(Diagnostic::new(
                            self.peek().pos,
                            "expected an integer slice element type",
                        ));
                    };
                    self.at += 1;
                    self.expect("]")?;
                    return Ok(Ty::Slice(Borrow { item, exclusive }));
                }
                Some(exclusive)
            } else {
                None
            };
            self.expect("Vec")?;
            self.expect("<")?;
            let item = self.vector_item()?;
            let ty = match borrow {
                Some(exclusive) => Ty::VectorRef(Borrow { item, exclusive }),
                None => Ty::Vector(item),
            };
            if self.peek().text == ">=" {
                self.tokens[self.at] = Token {
                    text: "=",
                    pos: self.peek().pos + 1,
                };
            } else {
                self.expect(">")?;
            }
            Ok(ty)
        } else if let Some(ty) = Ty::integer(self.peek().text) {
            self.at += 1;
            Ok(ty)
        } else if self.tokens.get(self.at + 1).is_some_and(|t| t.text == "::") {
            let module = self.ident()?;
            self.expect("::")?;
            let name = self.ident()?;
            Ok(Ty::Record(self.imported_record(
                module.text,
                name.text,
                module.pos,
            )?))
        } else if let Some(&id) = self.ids.records.get(self.peek().text) {
            self.at += 1;
            Ok(Ty::Record(id))
        } else if self.eat("str") {
            Ok(Ty::Str)
        } else if self.eat("bool") {
            Ok(Ty::Bool)
        } else {
            Err(Diagnostic::new(self.peek().pos, "expected type"))
        }
    }

    fn local(&self, token: Token) -> Result<usize, Diagnostic> {
        self.scope
            .get(token.text)
            .copied()
            .ok_or_else(|| Diagnostic::new(token.pos, format!("unknown binding '{}'", token.text)))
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
