use super::*;

// C11 keywords, generated symbols, and names used by the C headers and runtime.
pub(super) fn reserved_c_symbol(name: &str) -> bool {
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

impl<'s> Parser<'s, '_> {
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
}

pub(super) fn definitions<'s>(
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
