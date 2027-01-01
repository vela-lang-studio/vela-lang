.intel_syntax noprefix
.text

# rdi is a signed integer, esi requests a newline, edx selects the output stream.
.global print_i64
print_i64:
    sub rsp, 32
    mov r8, rdi
    mov r9d, edx
    mov rax, rdi
    test rax, rax
    jns .Lmagnitude
    neg rax
.Lmagnitude:
    test esi, esi
    lea rsi, [rsp + 32]
    jz .Ldigits
    dec rsi
    mov byte ptr [rsi], 10
.Ldigits:
    mov ecx, 10
.Ldigit:
    xor edx, edx
    div rcx
    add dl, 48
    dec rsi
    mov byte ptr [rsi], dl
    test rax, rax
    jnz .Ldigit
    test r8, r8
    jns .Lpositive
    dec rsi
    mov byte ptr [rsi], 45
.Lpositive:
    mov edi, r9d
    lea rdx, [rsp + 32]
    sub rdx, rsi
    call .Lwrite
    add rsp, 32
    ret

# Linux write may complete only part of a request or be interrupted.
.Lwrite:
    test rdx, rdx
    jz .Lwritten
.Lmore:
    mov eax, 1
    syscall
    cmp rax, -4
    je .Lmore
    test rax, rax
    jle .Lfailed
    add rsi, rax
    sub rdx, rax
    jnz .Lmore
.Lwritten:
    ret
.Lfailed:
    mov edi, 1
    mov eax, 60
    syscall
    ud2

.macro failure symbol, message
.global \symbol
\symbol:
    lea rsi, [rip + .Lreason\@]
    mov edx, .Lend\@ - .Lreason\@
    jmp .Lerror
.Lreason\@:
    .ascii ": \message\n"
.Lend\@:
.endm

failure overflow, "integer overflow"
failure zero, "division by zero"

.Lprefix:
    .ascii "error at byte "
.Lerror:
    push rsi
    push rdx
    push rdi
    mov edi, 2
    lea rsi, [rip + .Lprefix]
    mov edx, .Lerror - .Lprefix
    call .Lwrite
    pop rdi
    xor esi, esi
    mov edx, 2
    call print_i64
    pop rdx
    pop rsi
    mov edi, 2
    call .Lwrite
    jmp .Lfailed

failure precondition, "precondition failed"
failure postcondition, "postcondition failed"
failure invariant, "loop invariant failed"
failure assertion, "assertion failed"

failure byte_range, "byte out of range"
failure text_bounds, "text index out of bounds"

.global read_byte
read_byte:
    push 0
.Lread:
    xor eax, eax
    xor edi, edi
    mov rsi, rsp
    mov edx, 1
    syscall
    cmp rax, -4
    je .Lread
    test rax, rax
    js .Lfailed
    pop rax
    jnz .Lhave_byte
    mov rax, -1
.Lhave_byte:
    ret

.global write_byte
write_byte:
    push rax
    mov edi, 1
    mov rsi, rsp
    mov edx, 1
    call .Lwrite
    add rsp, 8
    ret

.global print_text
print_text:
    lea rsi, [rax + 8]
    mov rdx, [rax]
    mov edi, 1
    jmp .Lwrite
