#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/child.rs"]
mod child;

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const START: &str = ".intel_syntax noprefix\n.text\n";

// Only the test harness owns input, output, and process arguments.
const MAIN: &str = r#"
fn main() {
    let mut source = vec::new();
    let mut b = io::read();
    while b >= 0 {
        vec::push(&mut source, b);
        b = io::read();
    }
    let mut symbols = vec::new();
    let image = asm_runtime(&source, env::count() > 0, &mut symbols);
    let mut p = 0;
    while p < vec::len(&symbols) {
        io::print(vec::get(&symbols, p));
        io::write(32);
        let n = vec::get(&symbols, p + 1);
        p = p + 2;
        let end = p + n;
        while p < end {
            io::write(vec::get(&symbols, p));
            p = p + 1;
        }
        io::write(10);
    }
    io::write(10);
    p = 0;
    while p < vec::len(&image) {
        io::write(vec::get(&image, p));
        p = p + 1;
    }
    return;
}
"#;

fn success(cmd: &mut Command) -> Vec<u8> {
    let result = child::output(cmd);
    assert!(result.status.success(), "{cmd:?}: {result:?}");
    result.stdout
}

struct Assembler(tempfile::TempDir);

impl Assembler {
    fn new() -> Self {
        let folder = Path::new("bootstrap/assembler/x86_64");
        let mut code = String::new();
        for file in fs::read_to_string(folder.join("sources")).unwrap().lines() {
            code.push_str(&fs::read_to_string(folder.join(file)).unwrap());
            code.push('\n');
        }
        code.push_str(MAIN);
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("test.xeno"), code).unwrap();
        success(
            Command::new(env!("CARGO_BIN_EXE_xeno"))
                .current_dir(tmp.path())
                .args(["build", "test.xeno", "-o", "test"]),
        );
        Self(tmp)
    }

    fn assemble(&self, code: &str, object: bool) -> Output {
        let dir = self.0.path();
        fs::write(dir.join("input"), code).unwrap();
        let mut tool = Command::new(dir.join("test"));
        tool.current_dir(dir)
            .env_clear()
            .stdin(fs::File::open(dir.join("input")).unwrap());
        if object {
            tool.arg("object");
        }
        child::output(&mut tool)
    }

    fn image(&self, code: &str, object: bool) -> (String, Vec<u8>) {
        let out = self.assemble(code, object);
        assert!(out.status.success(), "{out:?}");
        let split = out.stdout.iter().position(|&b| b == 10).unwrap();
        let mut at = split;
        if at > 0 {
            at = out.stdout.windows(2).position(|w| w == b"\n\n").unwrap() + 1;
        }
        (
            String::from_utf8(out.stdout[..at].into()).unwrap(),
            out.stdout[at + 1..].into(),
        )
    }
}

#[test]
fn labels_and_code_come_from_the_source() {
    let code = format!(
        "{START}# inputs\n.global start\nstart:\n ret\n.global next\nnext:\n syscall\n ud2\n"
    );
    assert_eq!(
        Assembler::new().image(&code, true),
        ("0 start\n1 next\n".into(), vec![0xc3, 0x0f, 5, 0x0f, 0x0b])
    );
}

fn reference(source: &str, object: bool) -> (String, Vec<u8>) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("runtime.S"), source).unwrap();
    let mut assemble = Command::new("as");
    assemble.current_dir(dir).arg("--64");
    if object {
        assemble.args(["--defsym", "XENO_BOOTSTRAP_OBJECT=1"]);
    }
    success(assemble.args(["runtime.S", "-o", "unit.o"]));
    success(Command::new("ld").current_dir(dir).args([
        "-nostdlib",
        "-Ttext=0",
        "--entry=0",
        "-o",
        "unit",
        "unit.o",
    ]));
    success(
        Command::new("objcopy")
            .current_dir(dir)
            .args(["-O", "binary", "-j", ".text", "unit", "image"]),
    );
    let symbols = String::from_utf8(success(Command::new("nm").current_dir(dir).args([
        "--defined-only",
        "-g",
        "unit",
    ])))
    .unwrap();
    let mut exports = Vec::new();
    for line in symbols.lines() {
        let mut fields = line.split_whitespace();
        let offset = usize::from_str_radix(fields.next().unwrap(), 16).unwrap();
        let kind = fields.next().unwrap();
        let name = fields.next().unwrap();
        if kind == "T" && !name.starts_with('_') {
            exports.push((offset, name));
        }
    }
    exports.sort_unstable();
    let table = exports
        .into_iter()
        .map(|(n, name)| format!("{n} {name}\n"))
        .collect();
    (table, fs::read(dir.join("image")).unwrap())
}

fn compare(assembler: &Assembler, source: &str, object: bool) {
    let (symbols, bytes) = assembler.image(source, object);
    let (names, expected) = reference(source, object);
    let equal = bytes
        .iter()
        .zip(&expected)
        .take_while(|pair| pair.0 == pair.1)
        .count();
    let window = |data: &[u8]| data[equal.saturating_sub(8)..data.len().min(equal + 10)].to_vec();
    assert!(
        bytes == expected,
        "first difference at {equal:#x}, our bytes {:02x?}, expected {:02x?}",
        window(&bytes),
        window(&expected)
    );
    assert_eq!(symbols, names);
}

#[test]
fn register_widths_and_immediates_have_the_same_encoding_as_the_linked_reference() {
    let code = format!(
        "{START}
        .global entry
        entry:
            mov rax,-1
            mov r9d,0x44332211
            mov r14,r9
            mov rcx,rax
            mov r8b,dl
            mov sil,bl
            mov al,255
            push r15
            push -1
            push 128
            pop rcx
            add dl,48
            add rdx,rdx
            sub rsi,128
            cmp eax,0x8000
            cmp rax,-4
            cmp r14,rsi
            or esi,0x80900
            and eax,0xf000
            test r8b,r8b
            xor r10d,r10d
            neg esi
            div rcx
            dec rsi
            inc r12
            shr rdx,4
            movzx eax,al
            sete bl
            jmp rcx
        "
    );
    compare(&Assembler::new(), &code, true);
}

#[test]
fn byte_vectors_stack_slots_and_scaled_indexes_match_the_reference() {
    let code = format!(
        "{START}
        .global example
        example:
            lea rsi,[rsp+32]
            lea rdx,[8*rcx + 16]
            lea r12,[r9+r10*4 - 256]
            mov rdx,[rsi + rdi*8 + 8]
            mov [rsi+rax+16],r8b
            mov r8b,[rsi]
            movzx ecx,word ptr [rsi+16]
            movzx r8d,byte ptr [r12+127]
            mov dword ptr [rdi],0x6e65782e
            mov word ptr [rdi+4],0x2d6f
            mov byte ptr [rsi],10
            add byte ptr [rsi],23
            mov qword ptr [rsp + 128],-1
            mov qword ptr [r13],0
            mov rax,[rbp]
            mov [r8 + r12*8 + 1000],r15
            cmp byte ptr [r14 - 1],'/'
            cmp word ptr [rsi],0x2e2e
            cmp qword ptr [r12 + 16],0
            cmp rax,[rsp + 4300]
            inc qword ptr [rax]
            dec qword ptr [r9]
            add [rsi],rax
            xchg [r14],rax
            cmove rbx,[rsp + 48]
            lodsb
            stosb
            repe cmpsb
            repe cmpsq
            cmpsd
            ret
    "
    );
    compare(&Assembler::new(), &code, false);
}

#[test]
fn stack_constants_and_inline_messages_come_from_the_selected_assembly() {
    let code = format!(
        r#"{START}
        .global tail
        .equ .Lframe, 144
        .equ .Lslot, 8
        .global sample
        sample:
            sub rsp,.Lframe
            mov rdi,[rsp + .Lslot + 4]
            mov dword ptr [rsp + .Lslot],.Lframe
            add rsp,.Lframe
            ret
        .ascii "a#b\n\t\"\\ 7" # comment
        .ifdef XENO_BOOTSTRAP_OBJECT
            .global object
            object:
                .asciz "非 ASCII"
        .endif
        .global zzz
        zzz:
        tail: ret
    "#
    );
    let compiler = Assembler::new();
    compare(&compiler, &code, false);
    compare(&compiler, &code.replace('\n', "\r\n"), true);
}

#[test]
fn branch_distances_include_later_widenings_and_global_calls() {
    let compiler = Assembler::new();
    for n in [
        0, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 500,
    ] {
        let code = format!(
            "{START}
            .global before
            before:
                jmp .Lmiddle
                je end
                {}
            .Lmiddle:
                jne before
                call before
                jae .Lmiddle
                jmp end
                call end
            .global end
            end:
                ret\n",
            "ret\n".repeat(n)
        );
        compare(&compiler, &code, true);
    }
}

#[test]
fn rip_relative_data_and_label_distances_follow_final_instruction_offsets() {
    let source = format!(
        r#"{START}
        .global entry
        entry:
            lea r8,[rip+.Lmsg]
            mov edx,.Lend-.Lmsg
            jmp .Lend
        .Lmsg:
            .ascii "{}"
        .Lend:
            lea rsi,[rip + .Lmsg + 1]
            mov ecx,.Lend-entry
            ret
    "#,
        "x".repeat(256)
    );
    compare(&Assembler::new(), &source, true);
}

#[test]
fn each_runtime_message_expands_its_source_and_private_labels() {
    let source = format!(
        r#"{START}
        .macro trap export, details
        .global \export
        \export:
            lea rsi,[rip + .Ldata\@]
            mov edx,.Lafter\@ - .Ldata\@
            jmp .Lcommon
        .Ldata\@:
            .ascii "error: \details\n"
        .Lafter\@:
        .endm
        trap first,"small"
        trap longer, "many bytes in a diagnostic"
        trap _hidden,"not exported"
        .Lcommon:
            ret
        "#
    );
    compare(&Assembler::new(), &source, true);
}

#[test]
fn both_runtime_variants_match_the_linked_text_and_every_public_symbol() {
    let compiler = Assembler::new();
    let source = include_str!("../src/backends/x86_64/runtime.S");
    for object in [false, true] {
        compare(&compiler, source, object);
    }
}

fn rejects(asm: &Assembler, before: &str, error_at: &str, message: &str, object: bool) {
    let source = format!("{START}{before}{error_at}\n");
    let out = asm.assemble(&source, object);
    let offset = START.len() + before.len();
    assert_eq!(out.status.code(), Some(1), "{source}: {out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("#error runtime.S byte {offset} {message}\n"),
        "{source}"
    );
}

#[test]
fn invalid_instructions_refer_to_the_original_byte_even_after_macro_expansion() {
    let asm = Assembler::new();
    let prelude = "# 前置注释\r\n.ifdef XENO_BOOTSTRAP_OBJECT\r\n ret\r\n.endif\r\n";
    for object in [false, true] {
        rejects(
            &asm,
            prelude,
            "bad_opcode 1",
            "unsupported instruction",
            object,
        );
        rejects(
            &asm,
            &format!("{prelude}.macro fatal label, msg\n\\label:\n  "),
            "bad_opcode rax\n.endm\nfatal error, \"UTF-8 消息\"",
            "unsupported instruction",
            object,
        );
        rejects(
            &asm,
            prelude,
            ".include \"file\"",
            "unsupported instruction",
            object,
        );
    }
    let source = format!("{START}.ifdef XENO_BOOTSTRAP_OBJECT\nbad_opcode\n.endif\nret\n");
    assert_eq!(asm.image(&source, false), (String::new(), vec![0xc3]));
}

#[test]
fn invalid_operands_and_ambiguous_numbers_never_silently_change_the_encoding() {
    let asm = Assembler::new();
    for (line, reason) in [
        (r"mov al,'\'", "expected single ASCII byte"),
        ("mov eax,010", "ambiguous integer"),
        ("mov eax,0x", "expected integer"),
        ("mov eax,0x100000000", "integer outside 32 bits"),
        ("mov al,256", "immediate out of range"),
        ("mov rax,0xffffffff", "immediate out of range"),
        ("shr rax,256", "immediate out of range"),
        ("mov rax,ecx", "operand width mismatch"),
        ("mov [rax],[rbx]", "two memory operands"),
        ("mov [rax],123", "missing memory width"),
        ("mov ax,", "missing second operand"),
        ("movzx eax,dword ptr [rdx]", "invalid zero extension"),
        ("mov rdi,[rax-2147483649]", "displacement out of range"),
        ("mov rsi,[rsp*2]", "invalid index register"),
        ("mov rdx,[rax + rdi*3]", "invalid index scale"),
        ("lea rdx,[ecx+1]", "invalid address register"),
        (".ascii \"hello", "unterminated string"),
        ("syscall 1", "trailing operands"),
    ] {
        rejects(&asm, "entry: ret\n  ", line, reason, true);
    }
}

#[test]
fn unresolved_or_ambiguous_names_and_incomplete_directives_fail_at_the_source() {
    let asm = Assembler::new();
    for (before, rest, message) in [
        ("", "rax: ret", "register used as symbol"),
        ("", "rAx: ret\njmp rAx", "register used as symbol"),
        ("", ".equ RAX,4\nmov rcx,RAX", "register used as symbol"),
        ("", ".global R14D", "register used as symbol"),
        ("", ".equ rip, 1", "register used as symbol"),
        ("", ".global invalid.name", "invalid exported name"),
        (".global ", "lost", "undefined global"),
        ("", "jmp .Lmissing", "undefined label"),
        ("", "lea rsi,[rip+missing]", "undefined label"),
        ("here:\n", "mov edx,here-missing", "undefined label"),
        ("dest:\n", "dest: ret", "duplicate label"),
        (".global dest\n", ".global dest", "duplicate global"),
        (".equ x,1\n", ".equ x,2", "duplicate constant"),
        (".equ x,1\n", "call x", "expected text label"),
        ("", ".ifdef XENO_BOOTSTRAP_OBJECT", "missing .endif"),
        ("", ".endif", "invalid .endif"),
        ("", ".macro foo symbol, message", "missing .endm"),
        (
            ".macro foo s, m\n.endm\n",
            "foo x,message",
            "invalid macro arguments",
        ),
        (
            ".macro foo s, m\n.endm\n",
            "foo 9,\"hi\"",
            "invalid macro arguments",
        ),
    ] {
        rejects(&asm, before, rest, message, true);
    }
}

#[test]
fn negative_low_byte_patterns_choose_the_shortest_encoding_for_the_operand_width() {
    let source = format!(
        "{START}
        .global sample
        sample:
            cmp eax,0xffffffff
            cmp ax,0xff80
            add rcx,127
            add r8d,0xffffff80
            sub word ptr [rbx],0xffff
            sub dword ptr [rbx],0xffffff7f
            or edx,0x0000ffff
            and r12w,0xff7f
            ret\n"
    );
    compare(&Assembler::new(), &source, true);
}

#[test]
fn changing_frame_offsets_messages_and_optional_exports_recomputes_the_whole_image() {
    let asm = Assembler::new();
    let source = include_str!("../src/backends/x86_64/runtime.S");
    let frame = source
        .lines()
        .find(|line| line.starts_with(".equ .Lpr_frame, "))
        .unwrap();
    assert_ne!(frame, ".equ .Lpr_frame, 256");
    let source = source
        .replace("integer overflow", &"溢出 ".repeat(36))
        .replace(frame, ".equ .Lpr_frame, 256")
        .replace(
            ".ifdef XENO_BOOTSTRAP_OBJECT",
            ".ifdef XENO_BOOTSTRAP_OBJECT\n.global optional_trap\noptional_trap:",
        );
    assert!(source.contains("溢出") && source.contains(".Lpr_frame, 256"));
    for object in [false, true] {
        compare(&asm, &source, object);
        let (names, _) = asm.image(&source, object);
        assert_eq!(names.contains("optional_trap"), object);
    }
}

#[test]
fn unsupported_conditional_branches_are_rejected_even_in_production_mode() {
    let asm = Assembler::new();
    for object in [false, true] {
        for directive in [".else", ".elseif 1", ".ELSE", ".elseIf 1"] {
            rejects(
                &asm,
                ".ifdef XENO_BOOTSTRAP_OBJECT\nret\n",
                &format!("{directive}\nud2\n.endif\nret"),
                "unsupported conditional branch",
                object,
            );
        }
    }
}
