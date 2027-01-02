mod arrays;
mod builtins;
mod link;
mod records;

use super::{Diagnostic, Program, ir::*};
pub(super) use link::{Group, Module, bind, program};
use std::collections::{BTreeSet, HashMap, HashSet};

// C11 keywords, generated symbols, and names used by the C headers and runtime.
fn reserved_c_symbol(name: &str) -> bool {
    const NAMES: &str = "
        main auto break case char const continue default do double enum float for goto inline
        int long register restrict short signed sizeof static struct switch typedef union
        unsigned void volatile NULL FILE EOF errno stdin stdout stderr size_t ptrdiff_t
        max_align_t offsetof
        div_t ldiv_t lldiv_t EXIT_FAILURE EXIT_SUCCESS RAND_MAX MB_CUR_MAX
        BUFSIZ FOPEN_MAX FILENAME_MAX L_tmpnam SEEK_CUR SEEK_END SEEK_SET TMP_MAX
        SIG_ATOMIC_MIN SIG_ATOMIC_MAX WCHAR_MIN WCHAR_MAX WINT_MIN WINT_MAX
        wchar_t fpos_t va_list bool true false exit abort atexit at_quick_exit quick_exit
        malloc calloc realloc aligned_alloc free bsearch qsort getenv system rand srand
        abs labs llabs div ldiv lldiv atol atoi atoll atof strtol strtoll strtoul strtoull
        strtod strtof strtold mblen mbtowc wctomb mbstowcs wcstombs
        remove rename tmpfile tmpnam fclose fflush fopen freopen setbuf setvbuf fprintf
        fscanf printf scanf snprintf sprintf sscanf vfprintf vfscanf vprintf vscanf
        vsnprintf vsprintf vsscanf fgetc fgets fputc fputs getc getchar putc putchar puts
        ungetc fread fwrite fgetpos fseek fsetpos ftell rewind clearerr feof ferror perror
        memcpy memmove memset memcmp memchr strlen strcmp strncmp strcpy strncpy strcat
        strncat strchr strstr strerror strtok strspn strcspn strpbrk strrchr strcoll strxfrm";
    name.starts_with('_')
        || name.starts_with("xeno_rt_")
        || (name.ends_with("_t") && (name.starts_with("int") || name.starts_with("uint")))
        || matches!(
            name.split(|c: char| c.is_ascii_digit() || c == '_').next(),
            Some("INT" | "UINT" | "INTPTR" | "UINTPTR" | "INTMAX" | "UINTMAX" | "SIZE" | "PTRDIFF")
        )
        || NAMES.split_ascii_whitespace().any(|word| name == word)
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
    matches!(name, "env" | "fs" | "io" | "vec" | "text" | "std") || crate::stdlib::reserved(name)
}

#[derive(Clone, Copy)]
struct Token<'s> {
    text: &'s str,
    pos: usize,
}

impl Token<'_> {
    fn is_number(self) -> bool {
        self.text.starts_with(|c: char| c.is_ascii_digit())
    }

    fn integer(self, negative: bool, ty: Ty) -> Result<i64, Diagnostic> {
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

fn unescape(token: Token) -> Result<String, Diagnostic> {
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

fn lex(mut source: &str, base: usize) -> Result<Vec<Token<'_>>, Diagnostic> {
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

    fn header(&mut self) -> Result<usize, Diagnostic> {
        let public = self.eat("pub");
        let abi = if self.eat("extern") {
            self.expect("\"C\"")?;
            if public { Abi::ExportC } else { Abi::ImportC }
        } else {
            Abi::Xeno
        };
        self.expect("fn")?;
        let name = self.ident()?;
        if abi != Abi::Xeno && reserved_c_symbol(name.text) {
            return Err(Diagnostic::new(
                name.pos,
                format!("reserved C symbol '{}'", name.text),
            ));
        }
        if self
            .ids
            .functions
            .insert(name.text, self.functions.len())
            .is_some()
        {
            return Err(Diagnostic::new(
                name.pos,
                format!("duplicate function '{}'", name.text),
            ));
        }
        self.expect("(")?;
        let mut locals = Vec::new();
        let mut names = HashSet::new();
        while !self.eat(")") {
            let ptr_len = self.eat("#");
            if ptr_len {
                self.expect("[")?;
                self.expect("ptr_len")?;
                self.expect("]")?;
            }
            let param = self.ident()?;
            if !names.insert(param.text) {
                return Err(Diagnostic::new(param.pos, "duplicate parameter"));
            }
            self.expect(":")?;
            let ty = self.ty()?;
            if ptr_len && (abi == Abi::Xeno || !matches!(ty, Ty::Slice(_))) {
                return Err(Diagnostic::new(
                    param.pos,
                    "#[ptr_len] requires a C ABI slice parameter",
                ));
            }
            if !ptr_len && abi != Abi::Xeno && matches!(ty, Ty::Slice(_)) {
                return Err(Diagnostic::new(
                    param.pos,
                    "C ABI slice parameters require #[ptr_len]",
                ));
            }
            locals.push(Local {
                mutable: false,
                name: param.text.into(),
                ty,
            });
            if !self.eat(",") {
                self.expect(")")?;
                break;
            }
        }
        let ret = if self.eat("->") { self.ty()? } else { Ty::Unit };
        if public
            && locals
                .iter()
                .map(|l| l.ty)
                .chain([ret])
                .any(|t| matches!(t, Ty::Record(id) if !self.records[id].public))
        {
            return Err(Diagnostic::new(
                name.pos,
                "public signature uses a private struct",
            ));
        }
        if abi != Abi::Xeno {
            for (index, ty) in locals.iter().map(|p| p.ty).chain([ret]).enumerate() {
                match ty {
                    Ty::Slice(_) if index < locals.len() => {}
                    Ty::Record(id) => self.expose_record(id, name.pos)?,
                    Ty::Unit => {}
                    t if t.is_integer() => {}
                    _ => {
                        return Err(Diagnostic::new(
                            name.pos,
                            "C ABI requires integer parameters, public structs or #[ptr_len] slices and an integer, public struct or unit return",
                        ));
                    }
                }
            }
        }
        if ret.is_borrow() {
            return Err(Diagnostic::new(
                name.pos,
                "a call borrow cannot escape through return",
            ));
        }
        if name.text == "main" && (!locals.is_empty() || !matches!(ret, Ty::I64 | Ty::Unit)) {
            return Err(Diagnostic::new(
                name.pos,
                "expected fn main() or fn main() -> i64",
            ));
        }
        let uses_aggregates = locals
            .iter()
            .map(|l| l.ty)
            .chain([ret])
            .any(Ty::is_aggregate);
        self.functions.push(Function {
            uses_aggregates,
            // Standalone files expose their functions without a package namespace.
            public: public || self.package.is_none(),
            abi,
            name: name.text.into(),
            pos: name.pos,
            params: locals.len(),
            ret,
            locals,
            requires: Vec::new(),
            modifies: Vec::new(),
            captures: Vec::new(),
            ensures: Vec::new(),
            body: Block::default(),
        });
        let body = self.at;
        if abi == Abi::ImportC {
            self.expect(";")?;
            return Ok(body);
        }
        while matches!(
            self.peek().text,
            "requires" | "modifies" | "ensures" | "decreases"
        ) {
            let mut braces = 0;
            let mut brackets = 0;
            while braces != 0 || brackets != 0 || !self.eat(";") {
                match self.peek().text {
                    "[" => brackets += 1,
                    "]" if brackets > 0 => brackets -= 1,
                    ";" if brackets > 0 => {}
                    "{" => braces += 1,
                    "}" if braces > 0 => braces -= 1,
                    "" | ";" | "}" => {
                        return Err(Diagnostic::new(
                            self.peek().pos,
                            "expected ';' after contract",
                        ));
                    }
                    _ => {}
                }
                self.at += 1;
            }
        }
        self.expect("{")?;
        let mut level = 1;
        while level > 0 {
            match self.peek().text {
                "{" if level >= 64 => {
                    return Err(Diagnostic::new(
                        self.peek().pos,
                        "block nesting limit exceeded",
                    ));
                }
                "{" => level += 1,
                "}" => level -= 1,
                "" => return Err(Diagnostic::new(self.peek().pos, "expected '}'")),
                _ => {}
            }
            self.at += 1;
        }
        Ok(body)
    }

    fn local(&self, token: Token) -> Result<usize, Diagnostic> {
        self.scope
            .get(token.text)
            .copied()
            .ok_or_else(|| Diagnostic::new(token.pos, format!("unknown binding '{}'", token.text)))
    }

    fn capture(&mut self, pos: usize) -> Result<Expr, Diagnostic> {
        self.mode = Mode::Entry;
        let expr = self.expr(0)?;
        self.mode = Mode::Post;
        self.expect(")")?;
        let ty = expr.ty;
        if ty.is_owner() || ty.is_borrow() || ty == Ty::Unit {
            return Err(Diagnostic::new(pos, "old needs a copyable value"));
        }
        let f = &mut self.functions[self.current];
        let id = f.locals.len();
        f.locals.push(Local {
            name: String::new(),
            ty,
            mutable: false,
        });
        f.captures.push(expr);
        Ok(Expr {
            kind: Kind::Local(id),
            ty,
            pos,
        })
    }

    fn named(&mut self) -> Result<Expr, Diagnostic> {
        let Token { text, pos } = self.ident()?;
        if self.peek().text == "{"
            && let Some(&id) = self.ids.records.get(text)
            && !self.scope.contains_key(text)
        {
            return self.construct(id, pos);
        }
        let module = self.eat("::");
        let name = if module { self.ident()?.text } else { text };
        if module && self.peek().text == "{" {
            let id = self.imported_record(text, name, pos)?;
            return self.construct(id, pos);
        }
        if module || self.peek().text == "(" {
            self.expect("(")?;
            if !module && text == "old" && self.mode != Mode::Code {
                if self.mode != Mode::Post {
                    return Err(Diagnostic::new(
                        pos,
                        "old is only allowed in a postcondition",
                    ));
                }
                return self.capture(pos);
            }
            if module && text == "mem" && matches!(name, "size_of" | "align_of" | "offset_of") {
                return self.layout_query(name, pos);
            }
            let observation = module
                && matches!(
                    (text, name),
                    ("vec", "len" | "get") | ("text", "len" | "byte")
                );
            if self.mode != Mode::Code && !observation {
                return Err(Diagnostic::new(pos, "calls are not allowed in contracts"));
            }
            if module && text == "vec" && name == "new" {
                let item = if self.eat(")") {
                    Integer::I64
                } else {
                    let item = self.vector_item()?;
                    self.eat(",");
                    self.expect(")")?;
                    item
                };
                return Ok(Expr {
                    kind: Kind::Builtin(Builtin::VecNew, Vec::new()),
                    ty: Ty::Vector(item),
                    pos,
                });
            }
            let mut args = Vec::new();
            while !self.eat(")") {
                args.push(self.expr(0)?);
                if !self.eat(",") {
                    self.expect(")")?;
                    break;
                }
            }
            if module && builtin_module(text) && !self.imports.contains_key(text) {
                return builtins::call(text, name, pos, args);
            }
            let id = if module {
                let namespace = self.imports.get(text).ok_or_else(|| {
                    Diagnostic::new(pos, format!("'{text}' is not a direct dependency"))
                })?;
                let &id = namespace.functions.get(name).ok_or_else(|| {
                    Diagnostic::new(pos, format!("unknown function '{text}::{name}'"))
                })?;
                if !self.functions[id].public {
                    return Err(Diagnostic::new(
                        pos,
                        format!("function '{text}::{name}' is private"),
                    ));
                }
                id
            } else {
                *self
                    .ids
                    .functions
                    .get(text)
                    .ok_or_else(|| Diagnostic::new(pos, format!("unknown function '{text}'")))?
            };
            let function = &self.functions[id];
            check_arity(
                pos,
                module.then_some(text),
                name,
                function.params,
                args.len(),
            )?;
            for (arg, param) in args.iter().zip(&function.locals) {
                self.require(arg, param.ty)?;
            }
            Ok(Expr {
                kind: Kind::Call(id, args),
                ty: function.ret,
                pos,
            })
        } else {
            let locals = &self.functions[self.current].locals;
            let id = self.local(Token { text, pos })?;
            Ok(Expr {
                kind: if locals[id].ty.is_borrow() {
                    Kind::Borrow(id)
                } else {
                    Kind::Local(id)
                },
                ty: locals[id].ty,
                pos,
            })
        }
    }

    fn expression(&mut self) -> Result<Expr, Diagnostic> {
        self.remaining = 128;
        self.expr(0)
    }

    fn expr(&mut self, min: u8) -> Result<Expr, Diagnostic> {
        if self.remaining == 0 {
            return Err(Diagnostic::new(
                self.peek().pos,
                "expression complexity limit exceeded",
            ));
        }
        self.remaining -= 1;
        let first = self.peek();
        let pos = first.pos;
        if self.mode == Mode::Entry
            && (first.text == "result"
                || first.text == "&" && self.tokens[self.at + 1].text == "result")
        {
            return Err(Diagnostic::new(pos, "result is unavailable at entry"));
        }
        let mut lhs = if self.eat("[") {
            self.array_literal(pos)?
        } else if self.eat("(") {
            let inner = self.expr(0)?;
            self.expect(")")?;
            inner
        } else if self.mode == Mode::Post
            && first.text == "&"
            && self.tokens[self.at + 1].text == "result"
        {
            let Ty::Vector(item) = self.functions[self.current].ret else {
                return Err(Diagnostic::new(pos, "expected a returned vector to borrow"));
            };
            self.at += 2;
            Expr {
                kind: Kind::Result,
                ty: Ty::VectorRef(Borrow {
                    item,
                    exclusive: false,
                }),
                pos,
            }
        } else if self.eat("&") {
            let exclusive = self.eat("mut");
            let name = self.ident()?;
            let id = self.local(name)?;
            let local = &self.functions[self.current].locals[id];
            if local.ty.is_aggregate() || matches!(local.ty, Ty::Slice(_)) {
                self.view(id, name.pos, pos, exclusive)?
            } else {
                let Some(item) = local.ty.vector_item() else {
                    return Err(Diagnostic::new(pos, "expected vector to borrow"));
                };
                if self.mode == Mode::Post && local.ty.is_owner() {
                    return Err(Diagnostic::new(
                        pos,
                        "postconditions cannot borrow owned vector parameters",
                    ));
                }
                if exclusive && !(local.mutable || local.ty.is_exclusive()) {
                    return Err(Diagnostic::new(
                        pos,
                        "exclusive borrow needs a mutable vector",
                    ));
                }
                let base = Expr {
                    kind: Kind::Borrow(id),
                    ty: Ty::VectorRef(Borrow { item, exclusive }),
                    pos,
                };
                if self.peek().text == "[" {
                    self.slice(base, item, exclusive, pos)?
                } else {
                    base
                }
            }
        } else if first.is_number() || (first.text == "-" && self.tokens[self.at + 1].is_number()) {
            let negative = self.eat("-");
            let value = self.peek().integer(negative, Ty::I64)?;
            self.at += 1;
            Expr {
                kind: Kind::Int(value),
                ty: Ty::I64,
                pos,
            }
        } else if let Some(ty) = Ty::integer(first.text) {
            self.at += 1;
            self.expect("(")?;
            let kind =
                if ty == Ty::U64 && self.peek().is_number() && self.tokens[self.at + 1].text == ")"
                {
                    let value = self.peek().integer(false, ty)?;
                    self.at += 1;
                    Kind::Int(value)
                } else {
                    let inner = self.expr(0)?;
                    if !inner.ty.is_integer() {
                        return Err(Diagnostic::new(
                            inner.pos,
                            format!("expected integer, found {}", inner.ty),
                        ));
                    }
                    Kind::Cast(Box::new(inner))
                };
            self.expect(")")?;
            Expr { kind, ty, pos }
        } else if self.eat("-") || self.eat("!") || self.eat("~") {
            let inner = Box::new(self.expr(u8::MAX)?);
            let (kind, ty) = if first.text == "!" {
                inner.require(Ty::Bool)?;
                (Kind::Not(inner), Ty::Bool)
            } else {
                let ty = inner.ty;
                if !ty.is_integer() {
                    inner.require(Ty::I64)?;
                }
                let kind = if first.text == "~" {
                    let ones = Expr {
                        kind: Kind::Int(if ty.signed() { -1 } else { ty.max() as i64 }),
                        ty,
                        pos,
                    };
                    Kind::Binary(Op::BitXor, inner, Box::new(ones))
                } else {
                    Kind::Neg(inner)
                };
                (kind, ty)
            };
            Expr { kind, ty, pos }
        } else if first.text.starts_with('"') {
            self.at += 1;
            Expr {
                kind: Kind::Str(unescape(first)?.into()),
                ty: Ty::Str,
                pos,
            }
        } else if self.mode == Mode::Post && self.eat("result") {
            let ty = self.functions[self.current].ret;
            if ty == Ty::Unit {
                return Err(Diagnostic::new(pos, "unit function has no result"));
            }
            Expr {
                kind: Kind::Result,
                ty,
                pos,
            }
        } else if self.eat("true") || self.eat("false") {
            Expr {
                kind: Kind::Bool(first.text == "true"),
                ty: Ty::Bool,
                pos,
            }
        } else {
            self.named()?
        };
        if lhs.ty.is_aggregate() {
            self.functions[self.current].uses_aggregates = true;
        }
        loop {
            let pos = self.peek().pos;
            if self.eat("[") {
                let ty = match lhs.ty {
                    Ty::Array(a) => a.element(),
                    Ty::Slice(s) => Ty::Int(s.item),
                    _ => {
                        return Err(Diagnostic::new(
                            pos,
                            "expected a fixed array or slice before indexing",
                        ));
                    }
                };
                let index = self.index()?;
                lhs = Expr {
                    kind: Kind::Index(Box::new(lhs), Box::new(index)),
                    ty,
                    pos,
                };
                continue;
            }
            if !self.eat(".") {
                break;
            }
            let field = self.ident()?;
            if matches!(lhs.ty, Ty::Array(_) | Ty::Slice(_)) && field.text == "len" {
                self.expect("(")?;
                self.expect(")")?;
                lhs = Expr {
                    kind: Kind::Length(Box::new(lhs)),
                    ty: Ty::I64,
                    pos: field.pos,
                };
                continue;
            }
            let (index, ty) = self.member(lhs.ty, field)?;
            lhs = Expr {
                kind: Kind::Field(Box::new(lhs), index),
                ty,
                pos: field.pos,
            };
        }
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

    fn write_range(&mut self) -> Result<WriteRange, Diagnostic> {
        let name = self.ident()?;
        let param = self.local(name)?;
        let f = &self.functions[self.current];
        if !f.locals[param].ty.is_exclusive() {
            return Err(Diagnostic::new(
                name.pos,
                "modifies needs an exclusive vector parameter or slice",
            ));
        }
        if f.modifies.iter().any(|w| w.param == param) {
            return Err(Diagnostic::new(
                name.pos,
                "duplicate modifies range for parameter",
            ));
        }
        self.expect("[")?;
        self.mode = Mode::Entry;
        let start = self.expression()?;
        start.require(Ty::I64)?;
        self.expect("..")?;
        let end = self.expression()?;
        end.require(Ty::I64)?;
        self.expect("]")?;
        self.expect(";")?;
        self.mode = Mode::Code;
        Ok(WriteRange {
            pos: name.pos,
            param,
            start,
            end,
        })
    }

    fn clause(&mut self, mode: Mode, ty: Ty) -> Result<Expr, Diagnostic> {
        self.mode = mode;
        let expr = self.expression()?;
        expr.require(ty)?;
        self.expect(";")?;
        self.mode = Mode::Code;
        Ok(expr)
    }

    fn ranked_block(&mut self) -> Result<Block, Diagnostic> {
        if !self.eat("decreases") {
            return self.block();
        }
        let measure = self.clause(Mode::Spec, Ty::I64)?;
        if self.peek().text == "decreases" {
            return Err(Diagnostic::new(
                self.peek().pos,
                "duplicate decreases clause",
            ));
        }
        let mut body = self.block()?;
        body.decreases = Some(Box::new(measure));
        Ok(body)
    }

    fn block(&mut self) -> Result<Block, Diagnostic> {
        self.expect("{")?;
        let mut introduced = Vec::new();
        let mut block = Block::default();
        while !self.eat("}") {
            if block.returns {
                return Err(Diagnostic::new(self.peek().pos, "unreachable statement"));
            }
            let statement = if self.eat("if") {
                let condition = self.expression()?;
                condition.require(Ty::Bool)?;
                let yes = self.block()?;
                let no = if self.eat("else") {
                    self.block()?
                } else {
                    Block::default()
                };
                block.returns = yes.returns && no.returns;
                Stmt::If(condition, yes, no)
            } else if self.eat("while") {
                let test = self.expression()?;
                test.require(Ty::Bool)?;
                let mut invariants = Vec::new();
                while self.eat("invariant") {
                    invariants.push(self.clause(Mode::Spec, Ty::Bool)?);
                }
                Stmt::While(test, invariants, self.ranked_block()?)
            } else if self.eat("assert") {
                Stmt::Assert(self.clause(Mode::Code, Ty::Bool)?)
            } else if self.eat("let") {
                let mutable = self.eat("mut");
                let name = self.ident()?;
                if self.scope.contains_key(name.text) {
                    return Err(Diagnostic::new(name.pos, "binding already in scope"));
                }
                let annotation = if self.eat(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.expect("=")?;
                let value = self.expression()?;
                if value.ty.is_borrow() {
                    return Err(Diagnostic::new(value.pos, "a call borrow cannot be stored"));
                }
                if value.ty == Ty::Unit {
                    return Err(Diagnostic::new(value.pos, "cannot bind a unit result"));
                }
                if let Some(ty) = annotation {
                    self.require(&value, ty)?;
                }
                self.expect(";")?;
                let locals = &mut self.functions[self.current].locals;
                let id = locals.len();
                locals.push(Local {
                    name: name.text.into(),
                    ty: value.ty,
                    mutable,
                });
                self.scope.insert(name.text.to_owned(), id);
                introduced.push(name.text);
                Stmt::Let(id, value)
            } else if self.eat("return") {
                let ret = self.functions[self.current].ret;
                let value = if ret == Ty::Unit {
                    Expr {
                        kind: Kind::Unit,
                        ty: ret,
                        pos: self.peek().pos,
                    }
                } else {
                    let value = self.expression()?;
                    self.require(&value, ret)?;
                    value
                };
                self.expect(";")?;
                block.returns = true;
                Stmt::Return(value)
            } else if self
                .tokens
                .get(self.at + 1)
                .is_some_and(|t| matches!(t.text, "(" | "::"))
            {
                let value = self.expression()?;
                self.require(&value, Ty::Unit)?;
                self.expect(";")?;
                Stmt::Eval(value)
            } else {
                let name = self.ident()?;
                let id = self.local(name)?;
                let ty = self.functions[self.current].locals[id].ty;
                let (mut path, mut expected) = if self.eat(".") {
                    self.field_path(ty)?
                } else {
                    (FieldPath::default(), ty)
                };
                let pos = self.peek().pos;
                if self.eat("[") {
                    self.remaining = 128;
                    let container = expected;
                    expected = match container {
                        Ty::Array(a) => {
                            path.size = a.size();
                            a.element()
                        }
                        Ty::Slice(s) if s.exclusive => Ty::Int(s.item),
                        Ty::Slice(_) => {
                            return Err(Diagnostic::new(pos, "cannot write to a shared slice"));
                        }
                        _ => {
                            return Err(Diagnostic::new(
                                pos,
                                "expected a fixed array or writable slice before indexing",
                            ));
                        }
                    };
                    let index = self.index()?;
                    path.element = Some(Box::new(Element {
                        index,
                        container,
                        pos,
                    }));
                }
                self.expect("=")?;
                let value = self.expression()?;
                if !(self.functions[self.current].locals[id].mutable
                    || matches!(ty, Ty::Slice(_)) && ty.is_exclusive() && path.element.is_some())
                {
                    return Err(Diagnostic::new(
                        name.pos,
                        "cannot assign to immutable binding",
                    ));
                }
                self.expect(";")?;
                self.require(&value, expected)?;
                if path.indices.is_empty() && path.element.is_none() {
                    Stmt::Assign(id, value)
                } else {
                    Stmt::Update(id, ty, path, value)
                }
            };
            block.stmts.push(statement);
        }
        for name in introduced {
            self.scope.remove(name);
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

fn definitions<'s>(
    package: Option<&'s str>,
    tokens: Vec<Token<'s>>,
    functions: &mut Vec<Function>,
    records: &mut Vec<Record>,
    arrays: &mut BTreeSet<Array>,
    imports: HashMap<&'s str, &Namespace<'s>>,
    signatures_only: bool,
) -> Result<Namespace<'s>, Diagnostic> {
    let first = functions.len();
    let mut parser = Parser {
        package,
        mode: Mode::Code,
        remaining: 0,
        tokens,
        at: 0,
        functions,
        ids: Namespace::default(),
        records,
        arrays,
        imports,
        current: first,
        scope: HashMap::new(),
    };
    let mut starts = Vec::new();
    while !parser.peek().text.is_empty() {
        if parser.peek().text == "struct"
            || (parser.peek().text == "pub" && parser.tokens[parser.at + 1].text == "struct")
        {
            parser.record()?;
        } else {
            starts.push(parser.header()?);
        }
    }
    if signatures_only {
        return Ok(parser.ids);
    }
    for (offset, start) in starts.into_iter().enumerate() {
        let id = first + offset;
        if parser.functions[id].abi == Abi::ImportC {
            continue;
        }
        parser.current = id;
        parser.at = start;
        parser.scope.clear();
        for (id, local) in parser.functions[id].locals.iter().enumerate() {
            parser.scope.insert(local.name.clone(), id);
        }
        while parser.eat("requires") {
            let pre = parser.clause(Mode::Spec, Ty::Bool)?;
            parser.functions[id].requires.push(pre);
        }
        while parser.eat("modifies") {
            let range = parser.write_range()?;
            parser.functions[id].modifies.push(range);
        }
        while parser.eat("ensures") {
            let post = parser.clause(Mode::Post, Ty::Bool)?;
            parser.functions[id].ensures.push(post);
        }
        let body = parser.ranked_block()?;
        let function = &mut parser.functions[id];
        if !body.returns {
            return Err(Diagnostic::new(
                function.pos,
                "missing explicit return on some paths",
            ));
        }
        function.body = body;
    }
    Ok(parser.ids)
}
