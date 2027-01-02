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
    call .Ldecimal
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

# Format unsigned rax backwards from rsi, returning the first byte in rsi.
.Ldecimal:
    mov ecx, 10
.Ldigit:
    xor edx, edx
    div rcx
    add dl, 48
    dec rsi
    mov byte ptr [rsi], dl
    test rax, rax
    jnz .Ldigit
    ret

# Linux write may complete only part of a request or be interrupted.
.Lwrite_all:
    xor eax, eax
    test rdx, rdx
    jz .Lwritten
.Lmore:
    mov eax, 1
    syscall
    cmp rax, -4
    je .Lmore
    test rax, rax
    js .Lwritten
    jz .Lwrite_io_error
    add rsi, rax
    sub rdx, rax
    jnz .Lmore
.Lwritten:
    ret
.Lwrite_io_error:
    mov rax, -5             # EIO for an incomplete write with no progress
    ret

# Console output traps at the source position kept in r10.
.Lwrite:
    call .Lwrite_all
    test rax, rax
    jns .Lwritten
    cmp edi, 2
    je .Lfailed
    mov rdi, r10
    jmp _output_error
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
failure shift_range, "shift count out of range"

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

failure _input_error, "input error"
failure _output_error, "output error"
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
    mov rdi, r10
    js _input_error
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

# A diagnostic byte reports write failure to its caller.
.global write_error_byte
write_error_byte:
    push rax
    mov edi, 2
    mov rsi, rsp
    mov edx, 1
    call .Lwrite_all
    add rsp, 8
    shr rax, 63
    xor eax, 1
    ret

.global print_text
print_text:
    lea rsi, [rax + 8]
    mov rdx, [rax]
    mov edi, 1
    jmp .Lwrite

# The owner slot contains null or a mapping holding length, mapping size, then packed elements.
# A borrow addresses the slot, so growing a mapping cannot invalidate that borrow.
.global vec_len
vec_len:
    mov rax, [rdi]
    test rax, rax
    jz .Lempty
    mov rax, [rax]
.Lempty:
    ret

.global vec_pop
vec_pop:
    mov rax, [rdi]
    mov rdi, rcx
    test rax, rax
    jz _vec_empty
    cmp qword ptr [rax], 0
    je _vec_empty
    dec qword ptr [rax]
    mov rsi, [rax]
    mov rax, [rax + 8*rsi + 16]
    ret

.global vec_get
vec_get:
    call vec_index
    mov rax, [rax + 8*rsi + 16]
    ret

.global vec_set
vec_set:
    call vec_index
    mov [rax + 8*rsi + 16], rdx
    ret

# Check the logical index before forming any byte address. rsi and rdx are preserved.
.global vec_index
vec_index:
    mov rax, [rdi]
    mov rdi, rcx
    test rax, rax
    jz _vec_bounds
    cmp rsi, [rax]
    jae _vec_bounds
    ret

.global vec_push
vec_push:
    mov r11, rcx
    mov rax, [rdi]
    test rax, rax
    jz .Lneed_space
    mov rcx, [rax]
    lea rdx, [8*rcx + 16]
    cmp rdx, [rax + 8]
    jb .Lappend
.Lneed_space:
    call .Lgrow
.Lappend:
    mov [rax + 8*rcx + 16], rsi
    inc qword ptr [rax]
    ret

# Grow a null or full mapping for any element width. rsi retains the incoming value.
# Return the mapping in rax and the current logical length in rcx.
.global vec_grow
vec_grow:
    mov r11, rcx
    mov rax, [rdi]
.Lgrow:
    push r11                # source offset across mmap / mremap
    test rax, rax
    jz .Lallocate
    push rdi
    push rsi
    mov rdi, rax
    mov rsi, [rax + 8]
    mov rdx, rsi
    add rdx, rdx
    jo .Lallocation_error
    mov r10d, 1             # MREMAP_MAYMOVE
    mov eax, 25             # mremap
    syscall
    test rax, rax
    js .Lallocation_error
    mov [rax + 8], rdx
    jmp .Lallocated

.Lallocate:
    push rdi
    push rsi
    xor edi, edi
    mov esi, 4096
    mov edx, 3              # PROT_READ | PROT_WRITE
    mov r10d, 0x22          # MAP_PRIVATE | MAP_ANONYMOUS
    mov r8, -1
    xor r9d, r9d
    mov eax, 9              # mmap
    syscall
    test rax, rax
    js .Lallocation_error
    mov qword ptr [rax + 8], 4096
.Lallocated:
    pop rsi
    pop rdi
    add rsp, 8
    mov [rdi], rax
    mov rcx, [rax]
    ret
.Lallocation_error:
    mov rdi, [rsp + 16]
    jmp _vec_allocation

# Standalone ELF and C-hosted programs use the same process block in r12.
# It contains argc, argv and the directory lock fd + 1 (zero means unlocked).
.global host_enter
host_enter:
    pop rcx
    mov rax, [rsp]
    lea rdx, [rsp + 8]
    push 0                  # preserve entry alignment
    push 0
    push rdx
    push rax
    mov r12, rsp
    jmp rcx

.global arg_count
arg_count:
    mov rax, [r12]
    test rax, rax
    jz .Lcount_done
    dec rax
.Lcount_done:
    ret

failure _arg_bounds, "argument index out of bounds"

# rdi = index, rcx = source offset. Copy argv[index+1] to an owned byte vector.
.global arg
arg:
    call arg_count
    cmp rdi, rax
    jae .Lbad_argument
    mov rsi, [r12 + 8]
    mov rsi, [rsi + rdi*8 + 8]
.Largument_copy:
    push 0
    push rcx
.Larg_more:
    cmp byte ptr [rsi], 0
    je .Larg_done
    lea rdi, [rsp + 8]
    mov rcx, [rsp]
    call vec_grow
    mov rdx, [rax + 8]
    sub rdx, 16
.Larg_copy:
    mov r8b, [rsi]
    test r8b, r8b
    jz .Larg_stored
    mov [rax + rcx + 16], r8b
    inc rsi
    inc rcx
    cmp rcx, rdx
    jb .Larg_copy
    mov [rax], rcx
    jmp .Larg_more
.Larg_stored:
    mov [rax], rcx
.Larg_done:
    add rsp, 8
    pop rax
    ret
.Lbad_argument:
    mov rdi, rcx
    jmp _arg_bounds

# Compare a complete key up to the first '=' in each environment entry.
# Neither a NUL nor an '=' inside the requested name can match.
.global env_var
env_var:
    mov rdi, [rdi]
    test rdi, rdi
    jz .Lvar_missing
    cmp qword ptr [rdi], 0
    je .Lvar_missing
    mov rax, [r12]
    mov r8, [r12 + 8]
    lea r8, [r8 + rax*8 + 8]
.Lvar_next:
    mov rdx, [r8]
    test rdx, rdx
    jz .Lvar_missing
    add r8, 8
    xor eax, eax
.Lvar_byte:
    mov r9b, [rdx + rax]
    cmp rax, [rdi]
    je .Lvar_end
    test r9b, r9b
    jz .Lvar_next
    cmp r9b, 61
    je .Lvar_next
    cmp r9b, [rdi + rax + 16]
    jne .Lvar_next
    inc rax
    jmp .Lvar_byte
.Lvar_end:
    cmp r9b, 61
    jne .Lvar_next
    push rsi
    lea rsi, [rdx + rax + 1]
    call .Largument_copy
    push rax
    mov rax, [rsp + 8]
    call vec_drop
    pop rax
    pop rsi
    mov [rsi], rax
    mov eax, 1
    ret
.Lvar_missing:
    xor eax, eax
    ret

.global vec_drop
vec_drop:
    mov rdi, [rax]
    test rdi, rdi
    jz .Lfreed
    mov qword ptr [rax], 0
    mov rsi, [rdi + 8]
    mov eax, 11             # munmap
    syscall
    test rax, rax
    jnz .Lfailed
.Lfreed:
    ret

failure _vec_empty, "cannot pop an empty vector"
failure _vec_bounds, "vector index out of bounds"
failure _vec_allocation, "vector allocation failed"
failure array_bounds, "array index out of bounds"
failure slice_bounds, "slice out of bounds"

# Copy a borrowed byte vector to a PATH_MAX scratch buffer without mutating it.
# rdi = vector slot, rsi = buffer. A zero length signals a rejected path.
.Lpath:
    mov rdi, [rdi]
    test rdi, rdi
    jz .Linvalid_path
    mov rax, [rdi]
    test rax, rax
    jz .Linvalid_path
    cmp rax, 4096
    jae .Linvalid_path
    xor ecx, ecx
.Lpath_byte:
    mov dl, [rdi + rcx + 16]
    test dl, dl
    jz .Linvalid_path
    mov [rsi + rcx], dl
    inc rcx
    cmp rcx, rax
    jb .Lpath_byte
    mov byte ptr [rsi + rcx], 0
    ret
.Linvalid_path:
    xor eax, eax
    ret

# Only identity queries follow links. Neither lookup opens the target.
.global fs_same_file
fs_same_file:
    push r12
    sub rsp, 4384           # path and two x86-64 stat buffers
    mov r12, rsi
    mov rsi, rsp
    call .Lpath
    test rax, rax
    jz .Lsame_no
    mov rdi, rsp
    lea rsi, [rsp + 4096]
    mov eax, 4              # stat
    syscall
    test rax, rax
    jnz .Lsame_no
    mov rdi, r12
    mov rsi, rsp
    call .Lpath
    test rax, rax
    jz .Lsame_no
    mov rdi, rsp
    lea rsi, [rsp + 4240]
    mov eax, 4
    syscall
    test rax, rax
    jnz .Lsame_no
    mov rax, [rsp + 4096]   # st_dev
    cmp rax, [rsp + 4240]
    jne .Lsame_no
    mov rax, [rsp + 4104]   # st_ino
    cmp rax, [rsp + 4248]
    sete al
    movzx eax, al
    jmp .Lsame_done
.Lsame_no:
    xor eax, eax
.Lsame_done:
    add rsp, 4384
    pop r12
    ret

# Open an existing file (rdi = path, esi = flags) without following any symlink.
.Lopen:
    or esi, 0x80000         # O_CLOEXEC
    test esi, 0x200000      # O_PATH rejects status flags
    jnz .Lopen_how
    or esi, 0x900           # O_NOCTTY | O_NONBLOCK
.Lopen_how:
    push 4                  # RESOLVE_NO_SYMLINKS
    push 0                  # no create mode
    push rsi
    mov rsi, rdi
    mov rdi, -100           # AT_FDCWD
    mov rdx, rsp
    mov r10d, 24            # sizeof(struct open_how)
    mov eax, 437            # openat2
    syscall
    add rsp, 24
    ret

# Read from r13 into an initially empty byte-vector slot rdi.
# ebx != 0 selects directory names. Return EOF (0) or negative errno.
# The caller owns both slot and fd, and passes the source position in r15.
.Lread_into:
    push r14
    mov r14, rdi
.Lread_grow:
    mov rdi, r14
    mov rcx, r15
    call vec_grow
.Lread_more:
    mov rsi, [r14]
    mov rdx, [rsi + 8]
    mov rax, [rsi]
    sub rdx, 16
    sub rdx, rax
    jz .Lread_grow
    lea rsi, [rsi + rax + 16]
    mov rdi, r13
    test ebx, ebx
    jnz .Lread_names
    xor eax, eax            # read
    syscall
    cmp rax, -4
    je .Lread_more
    test rax, rax
    jle .Lread_return_status
    mov rsi, [r14]
    add [rsi], rax
    jmp .Lread_more
# Compact Linux dirent64 records into the same buffer. Each name retains
# its NUL terminator, so raw filenames can never overlap the next entry.
.Lread_names:
    cmp rdx, 512
    jb .Lread_grow
    mov eax, 217            # getdents64
    syscall
    cmp rax, -4
    je .Lread_more
    test rax, rax
    jle .Lread_return_status
    mov rdi, rsi
    lea rdx, [rsi + rax]
.Lnext_name:
    lea r8, [rsi + 24]
    cmp r8, rdx
    ja .Lread_bad_dirent
    movzx ecx, word ptr [rsi + 16]
    cmp ecx, 24
    jb .Lread_bad_dirent
    lea r8, [rsi + rcx]
    cmp r8, rdx
    ja .Lread_bad_dirent
    add rsi, 19
    cmp word ptr [rsi], 0x002e
    je .Lskip_name
    cmp word ptr [rsi], 0x2e2e
    jne .Lcopy_name
    cmp byte ptr [rsi + 2], 0
    je .Lskip_name
.Lcopy_name:
    cmp rsi, r8
    jae .Lread_bad_dirent
    lodsb
    stosb
    test al, al
    jnz .Lcopy_name
.Lskip_name:
    mov rsi, r8
    cmp rsi, rdx
    jb .Lnext_name
    mov rax, [r14]
    sub rdi, rax
    sub rdi, 16
    mov [rax], rdi
    jmp .Lread_more
.Lread_bad_dirent:
    mov rax, -5
.Lread_return_status:
    pop r14
    ret

# Read into a temporary mapping. Only replace the caller's owner on success.
# rdi = path slot, rsi = output slot, rcx = source position.
.Lself_path:
    .asciz "/proc/self/exe"
.global process_image
process_image:
    mov rsi, rdi
    mov edx, -1
    jmp .Lread_open
.global fs_read
fs_read:
    xor edx, edx
    jmp .Lread_open
.global fs_read_private
fs_read_private:
    mov edx, -2
    jmp .Lread_open
.global fs_list
fs_list:
    mov edx, 0x10000        # O_DIRECTORY
    jmp .Lread_open
.global fs_private_dir
fs_private_dir:
    mov edx, 0x210000       # O_PATH | O_DIRECTORY
.Lread_open:
    push rbx
    mov ebx, edx
    push r13
    push r14
    push r15
    push 0                  # temporary vector
    mov r14, rsi
    mov r15, rcx
    cmp ebx, -1
    jne .Lread_path
    xor ebx, ebx
    lea rdi, [rip + .Lself_path]
    mov esi, 0x80000        # O_RDONLY | O_CLOEXEC
    mov eax, 2              # open fixed image link
    syscall
    jmp .Lread_fd
.Lread_path:
    sub rsp, 4096
    mov rsi, rsp
    call .Lpath
    test rax, rax
    jz .Lbad_read_path
    mov rdi, rsp
    xor esi, esi
    test ebx, ebx
    js .Lread_resolve
    mov esi, ebx
.Lread_resolve:
    call .Lopen
    add rsp, 4096
.Lread_fd:
    test rax, rax
    js .Lread_failed
    mov r13, rax
    cmp ebx, 0x10000
    je .Lread_contents
    sub rsp, 144            # x86-64 struct stat
    mov rdi, r13
    mov rsi, rsp
    mov eax, 5              # fstat
    syscall
    mov r8, [rsp + 16]      # st_nlink
    mov edx, [rsp + 24]     # st_mode
    mov esi, [rsp + 28]     # st_uid
    add rsp, 144
    test rax, rax
    js .Lread_abort
    test ebx, ebx
    jz .Lread_regular
    test edx, 0x12          # group or other write access
    jnz .Lread_abort
    mov eax, 107            # geteuid
    syscall
    cmp eax, esi
    jne .Lread_abort
    cmp ebx, -2
    jne .Lprivate_directory
    cmp r8, 1
    jne .Lread_abort
    xor ebx, ebx
    jmp .Lread_regular
.Lprivate_directory:
    mov rdi, r13
    mov eax, 3              # close
    syscall
    test rax, rax
    sete al
    movzx eax, al
    jmp .Lread_return
.Lread_regular:
    and edx, 0xf000
    cmp edx, 0x8000         # S_IFREG
    jne .Lread_abort
.Lread_contents:
    mov rdi, rsp
    call .Lread_into
    test rax, rax
    js .Lread_abort
    mov rdi, r13
    mov eax, 3
    syscall
    test rax, rax
    jnz .Ldiscard_read
    mov rax, r14
    call vec_drop
    mov rax, [rsp]
    mov [r14], rax
    mov eax, 1
    jmp .Lread_return
.Lbad_read_path:
    add rsp, 4096
    jmp .Lread_failed
.Lread_abort:
    mov rdi, r13
    mov eax, 3
    syscall
.Ldiscard_read:
    mov rax, rsp
    call vec_drop
.Lread_failed:
    xor eax, eax
.Lread_return:
    add rsp, 8
    pop r15
    pop r14
    pop r13
    pop rbx
    ret

# rdi = path, rsi = shared. Keep a single owned descriptor until unlock or exit.
.global fs_lock
fs_lock:
    cmp qword ptr [r12 + 16], 0
    jne .Llock_failed
    push rsi
    sub rsp, 4096
    mov rsi, rsp
    call .Lpath
    test rax, rax
    jz .Llock_path
    mov rdi, rsp
    mov esi, 0x10000        # O_DIRECTORY
    call .Lopen
    test rax, rax
    js .Llock_path
    add rsp, 4096
    pop rsi
    mov rdi, rax
    neg esi
    add esi, 2              # false = LOCK_EX, true = LOCK_SH
.Llock_again:
    mov eax, 73             # flock
    syscall
    cmp rax, -4
    je .Llock_again
    test rax, rax
    jnz .Llock_close
    inc rdi
    mov [r12 + 16], rdi
    mov eax, 1
    ret
.Llock_path:
    add rsp, 4104
    jmp .Llock_failed
.Llock_close:
    mov eax, 3
    syscall
.Llock_failed:
    xor eax, eax
    ret

.global fs_unlock
fs_unlock:
    xor edi, edi
    xchg rdi, [r12 + 16]
    test rdi, rdi
    jz .Llock_failed
    dec rdi
    mov eax, 3
    syscall
    test rax, rax
    sete al
    movzx eax, al
    ret

# getcwd returns a zero-terminated absolute path. Reuse argv's byte copy.
.global fs_cwd
fs_cwd:
    push rdi
    push rcx
    sub rsp, 4096
    mov rdi, rsp
    mov esi, 4096
    mov eax, 79
    syscall
    test rax, rax
    jle .Lcwd_failed
    cmp byte ptr [rsp], '/'
    jne .Lcwd_failed
    mov rsi, rsp
    mov rcx, [rsp + 4096]
    call .Largument_copy
    mov [rsp], rax
    mov rax, [rsp + 4104]
    call vec_drop
    mov rdx, [rsp + 4104]
    mov rax, [rsp]
    mov [rdx], rax
    mov eax, 1
    jmp .Lcwd_return
.Lcwd_failed:
    xor eax, eax
.Lcwd_return:
    add rsp, 4112
    ret

# Open the parent once. rdi = path slot, rsi = caller's PATH_MAX buffer.
# Return the directory fd in rax (negative on failure) and leaf name in r14.
.Lparent:
    call .Lpath
    test rax, rax
    jz .Lparent_failed
    lea r14, [rsi + rax]
    cmp byte ptr [r14 - 1], '/'
    je .Lparent_failed
    lea rdi, [rip + .Ldot]
.Lparent_scan:
    cmp r14, rsi
    je .Lparent_open
    cmp byte ptr [r14 - 1], '/'
    je .Lparent_split
    dec r14
    jmp .Lparent_scan
.Lparent_split:
    mov byte ptr [r14 - 1], 0
    mov rdi, rsi
    cmp byte ptr [rsi], 0
    jne .Lparent_open
    lea rdi, [rip + .Lroot]
.Lparent_open:
    mov esi, 0x10000        # O_DIRECTORY
    jmp .Lopen
.Lparent_failed:
    mov rax, -1
    ret

.global fs_mkdir
fs_mkdir:
    push r14
    sub rsp, 4096
    mov rsi, rsp
    call .Lparent
    test rax, rax
    js .Lmkdir_result
    mov rdi, rax
    mov rsi, r14
    mov edx, 0x1c0          # 0700
    mov eax, 258            # mkdirat
    syscall
    mov r14, rax
    mov eax, 3
    syscall
    mov rax, r14
.Lmkdir_result:
    test rax, rax
    sete al
    movzx eax, al
    add rsp, 4096
    pop r14
    ret

.Lprivate_mode:
    mov eax, 0x180          # 0600
    test rdx, rdx
    jz .Lmode_ready
    mov eax, 0x1c0          # 0700
.Lmode_ready:
    ret

# Create a new regular file. Keep the inode anonymous until the write and fsync
# succeed, then link it relative to the very same opened parent directory.
# rdi = path slot, rsi = data slot, rdx = executable.
.global fs_create
fs_create:
    push rbx
    push r13
    push r14
    push r15
    mov r15, [rsi]
    call .Lprivate_mode
    mov ebx, eax
    sub rsp, 4096
    mov rsi, rsp
    call .Lparent
    test rax, rax
    js .Lcreate_failed
    mov r13, rax
    mov edx, ebx
    call .Lcreate_file
    mov rdi, r13
    mov eax, 3
    syscall
    mov eax, ebx
    jmp .Lcreate_return
.Lcreate_failed:
    xor eax, eax
.Lcreate_return:
    add rsp, 4096
    pop r15
    pop r14
    pop r13
    pop rbx
    ret

# Create r14 in r13 from r15 at mode edx. Return success in ebx.
.Lcreate_file:
    xor ebx, ebx
    call .Lstage
    test rax, rax
    js .Lcreate_done
    mov rdi, rax
    mov r10, r14
    call .Lpublish
    test rax, rax
    sete bl
    mov eax, 3
    syscall
.Lcreate_done:
    ret

# Stage r15's bytes in directory r13 with mode edx. Return an fd or -1.
.Lstage:
    push 4                  # RESOLVE_NO_SYMLINKS
    push rdx
    push 0x490001           # O_TMPFILE | O_WRONLY | O_CLOEXEC
    mov rdi, r13
    lea rsi, [rip + .Ldot]
    mov rdx, rsp
    mov r10d, 24
    mov eax, 437            # openat2
    syscall
    add rsp, 24
    test rax, rax
    js .Lstage_end
    test r15, r15
    jz .Lstage_end
    mov rdi, rax
    mov rdx, [r15]
    lea rsi, [r15 + 16]
    call .Lwrite_all
    test rax, rax
    jns .Lstage_written
.Lstage_abort:
    mov eax, 3
    syscall
    mov rax, -1
    ret
.Lstage_written:
    mov rax, rdi
.Lstage_end:
    ret

# Link the completed file rdi into directory r13 under name r10.
.Lpublish:
    mov eax, 74             # fsync
    syscall
    test rax, rax
    jnz .Lpublish_end
    lea rsi, [rip + .Ldot + 1]
    mov rdx, r13
    mov r8d, 0x1000         # AT_EMPTY_PATH
    mov eax, 265            # linkat
    syscall
.Lpublish_end:
    ret

# Open and lock the existing name relative to the bound parent.
.Lold_file:
    push 4                  # RESOLVE_NO_SYMLINKS
    push 0
    push 0x80902            # O_RDWR | O_CLOEXEC | O_NOCTTY | O_NONBLOCK
    mov rdi, r13
    mov rsi, r14
    mov rdx, rsp
    mov r10d, 24
    mov eax, 437
    syscall
    add rsp, 24
    test rax, rax
    js .Lold_return
    mov rdi, rax
    mov esi, 2              # LOCK_EX
.Lold_again:
    mov eax, 73
    syscall
    cmp rax, -4
    je .Lold_again
    test rax, rax
    jnz .Lstage_abort
    mov rax, rdi
.Lold_return:
    ret

# Compare the descriptor in rdi with the expected byte vector in rbx.
# Check EOF even if the stat size matched before staging.
.Lsame_bytes:
    sub rsp, 4096
    xor r8d, r8d
    test rbx, rbx
    jz .Lcompare_next
    mov r8, [rbx]
    lea r9, [rbx + 16]
.Lcompare_next:
    mov rsi, rsp
    mov edx, 4096
    xor eax, eax
    syscall
    cmp rax, -4
    je .Lcompare_next
    cmp rax, r8
    ja .Lcompare_bad
    test rax, rax
    jz .Lcompare_eof
    sub r8, rax
    mov rcx, rax
    mov r10, rdi
    mov rdi, r9
    repe cmpsb
    jne .Lcompare_bad
    mov r9, rdi
    mov rdi, r10
    jmp .Lcompare_next
.Lcompare_eof:
    test r8, r8
    sete al
    movzx eax, al
    jmp .Lcompare_end
.Lcompare_bad:
    xor eax, eax
.Lcompare_end:
    add rsp, 4096
    ret

# Write a fresh .xeno- prefix plus 16 hexadecimal digits to the buffer at rdi.
.Ltemp_name:
    mov esi, 8
    xor edx, edx
    mov eax, 318            # getrandom
    syscall
    cmp rax, 8
    jne .Ltemp_failed
    mov rdx, [rdi]
    mov dword ptr [rdi], 0x6e65782e
    mov word ptr [rdi + 4], 0x2d6f
    mov byte ptr [rdi + 22], 0
    mov ecx, 16
    lea r8, [rip + .Lhex]
.Ltemp_digit:
    mov eax, edx
    and eax, 15
    mov al, [r8 + rax]
    mov [rdi + rcx + 5], al
    shr rdx, 4
    dec ecx
    jnz .Ltemp_digit
    mov eax, 1
    ret
.Ltemp_failed:
    xor eax, eax
    ret
.Lhex:
    .ascii "0123456789abcdef"

# A zero mode requires the old bytes and preserves permissions (fs::replace).
# fs::publish selects private permissions and may create a missing product.
.equ .Lbefore, 4096        # x86-64 struct stat
.equ .Lafter, 4240
.equ .Loldfd, 4384
.equ .Lnewfd, 4392
.equ .Ltemporary, 4400
.equ .Lmode, 4424
.equ .Lreplace_frame, 4432
.global fs_publish
fs_publish:
    call .Lprivate_mode
    xor r8d, r8d
    mov r9, [rsi]
    jmp .Lupdate_file
.global fs_replace
fs_replace:
    xor eax, eax
    mov r8, [rsi]
    mov r9, [rdx]
.Lupdate_file:
    push rbx
    push r13
    push r14
    push r15
    sub rsp, .Lreplace_frame
    mov [rsp + .Lmode], eax
    mov rbx, r8
    mov r15, r9
    mov rsi, rsp
    call .Lparent
    test rax, rax
    js .Lreplace_bad
    mov r13, rax
    call .Lold_file
    test rax, rax
    jns .Lreplace_existing
    cmp rax, -2             # ENOENT
    jne .Lreplace_parent
    mov edx, [rsp + .Lmode]
    test edx, edx
    jz .Lreplace_parent
    call .Lcreate_file
    jmp .Lreplace_close_dir
.Lreplace_existing:
    mov [rsp + .Loldfd], rax
    mov rdi, rax
    lea rsi, [rsp + .Lbefore]
    mov eax, 5              # fstat
    syscall
    test rax, rax
    jnz .Lreplace_old
    cmp qword ptr [rsi + 16], 1
    jne .Lreplace_old
    mov edx, [rsi + 24]
    test edx, 0x92          # at least one write bit
    jz .Lreplace_old
    and edx, 0xfe00
    cmp edx, 0x8000         # regular, no set-id or sticky bits
    jne .Lreplace_old
    mov edx, [rsp + .Lmode]
    test edx, edx
    jnz .Lreplace_stage
    test rbx, rbx
    jz .Lreplace_size
    mov rdx, [rbx]
.Lreplace_size:
    cmp rdx, [rsi + 48]
    jne .Lreplace_old
    mov edx, 0x180          # 0600
.Lreplace_stage:
    call .Lstage
    test rax, rax
    js .Lreplace_old
    mov [rsp + .Lnewfd], rax
    cmp dword ptr [rsp + .Lmode], 0
    jne .Lreplace_ready
    mov rdi, rax
    mov esi, [rsp + .Lbefore + 24]
    and esi, 0x1ff
    mov eax, 91             # fchmod
    syscall
    test rax, rax
    jnz .Lreplace_new
    mov rdi, [rsp + .Loldfd]
    call .Lsame_bytes
    test eax, eax
    jz .Lreplace_new
.Lreplace_ready:
    lea rdi, [rsp + .Ltemporary]
    call .Ltemp_name
    test eax, eax
    jz .Lreplace_new
    mov rdi, [rsp + .Lnewfd]
    lea r10, [rsp + .Ltemporary]
    call .Lpublish
    test rax, rax
    jnz .Lreplace_new
    mov rdi, r13
    mov rsi, r14
    lea rdx, [rsp + .Lafter]
    mov r10d, 0x100         # AT_SYMLINK_NOFOLLOW
    mov eax, 262            # newfstatat
    syscall
    test rax, rax
    jnz .Lreplace_unlink
    lea rsi, [rsp + .Lbefore]
    mov rdi, rdx
    mov ecx, 3              # st_dev, st_ino, st_nlink
    repe cmpsq
    jne .Lreplace_unlink
    cmpsd                    # st_mode
    jne .Lreplace_unlink
    mov rax, [rsp + .Lbefore + 48]
    cmp rax, [rsp + .Lafter + 48]
    jne .Lreplace_unlink
    mov rdi, r13
    lea rsi, [rsp + .Ltemporary]
    mov rdx, r13
    mov r10, r14
    mov eax, 264            # renameat
    syscall
    test rax, rax
    jnz .Lreplace_unlink
    mov ebx, 1
    jmp .Lreplace_close
.Lreplace_unlink:
    mov rdi, r13
    lea rsi, [rsp + .Ltemporary]
    xor edx, edx
    mov eax, 263            # unlinkat
    syscall
.Lreplace_new:
    xor ebx, ebx
.Lreplace_close:
    mov rdi, [rsp + .Lnewfd]
    mov eax, 3
    syscall
    jmp .Lreplace_close_old
.Lreplace_old:
    xor ebx, ebx
.Lreplace_close_old:
    mov rdi, [rsp + .Loldfd]
    mov eax, 3
    syscall
    jmp .Lreplace_close_dir
.Lreplace_parent:
    xor ebx, ebx
.Lreplace_close_dir:
    mov rdi, r13
    mov eax, 3
    syscall
    mov eax, ebx
    jmp .Lreplace_done
.Lreplace_bad:
    xor eax, eax
.Lreplace_done:
    add rsp, .Lreplace_frame
    pop r15
    pop r14
    pop r13
    pop rbx
    ret
.Ldot:
    .asciz "."
.Lroot:
    .asciz "/"

.ifdef XENO_BOOTSTRAP_OBJECT
failure c_buffer_too_long, "C buffer too long"
failure c_buffer_null, "null C buffer"
failure c_buffer_alignment, "misaligned C buffer"
failure c_buffer_overflow, "C buffer address overflow"
failure c_buffer_overlap, "overlapping C buffers"
.endif

.global process_write_stderr
process_write_stderr:
    mov rsi, [rdi]
    mov eax, 1
    test rsi, rsi
    jz .Lwritten
    mov rdx, [rsi]
    add rsi, 16
    mov edi, 2
    call .Lwrite_all
    shr rax, 63
    xor eax, 1              # successful writes return a nonnegative count
    ret

# All process launches share the same input, capture and wait protocol.
# Keep the argv pointers and pending output in two private vector slots.
.equ .Lpr_argv, 0
.equ .Lpr_bytes, 8
.equ .Lpr_stdin, 16
.equ .Lpr_stdout, 24
.equ .Lpr_pipe, 32
.equ .Lpr_status, 40
.equ .Lpr_error, 48
.equ .Lpr_pos, 56
.equ .Lpr_stderr, 64
.equ .Lpr_mode, 72
.equ .Lpr_image, 80
.equ .Lpr_files, 88
.equ .Lpr_next, 96
.equ .Lpr_frame, 112
.global process_run_files
process_run_files:
    mov r8d, 3
    jmp .Lpr_enter
.global process_run_image
process_run_image:
    mov r8d, 2
    jmp .Lpr_enter
.global process_run_quiet
process_run_quiet:
    mov r8d, 1
    jmp .Lpr_enter
.global process_run
process_run:
    xor r8d, r8d
.Lpr_enter:
    push rbx
    push r13
    push r14
    push r15
    sub rsp, .Lpr_frame
    mov [rsp + .Lpr_pos], rcx
    mov qword ptr [rsp + .Lpr_argv], 0
    mov qword ptr [rsp + .Lpr_bytes], 0
    mov qword ptr [rsp + .Lpr_stdin], -1
    mov qword ptr [rsp + .Lpr_stdout], -1
    mov qword ptr [rsp + .Lpr_stderr], -1
    mov qword ptr [rsp + .Lpr_image], -1
    mov qword ptr [rsp + .Lpr_files], 0
    mov qword ptr [rsp + .Lpr_next], 0
    mov [rsp + .Lpr_mode], r8d
    mov r15, [rsi]
    mov r14, rdx
    mov r13, [rdi]
    cmp r8d, 2
    jne .Lpr_command
    mov rbx, -8             # ENOEXEC
    test r13, r13
    jz .Lpr_done
    cmp qword ptr [r13], 64
    jb .Lpr_done
    cmp dword ptr [r13 + 16], 0x464c457f
    jne .Lpr_done
    cmp dword ptr [r13 + 19], 0x01010246  # ELF64, little endian, version 1
    jne .Lpr_done
    jmp .Lpr_input
.Lpr_command:
    mov rbx, -22            # EINVAL
    test r13, r13
    jz .Lpr_done
    mov rax, [r13]
    test rax, rax
    jz .Lpr_done
    lea rsi, [r13 + 16]
    add rax, rsi
    cmp byte ptr [rax - 1], 0
    jne .Lpr_done
    mov rdx, rsi
.Lpr_path:
    cmp byte ptr [rdx], 0
    je .Lpr_done
    cmp byte ptr [rdx], 47
    lea rdx, [rdx + 1]
    jne .Lpr_path

    mov r13, rax
    xor ebx, ebx
.Lpr_argument:
    cmp byte ptr [rsi], 0
    jne .Lpr_arg_value
    inc rbx
.Lpr_arg_value:
    mov rdi, rsp
    mov rcx, [rsp + .Lpr_pos]
    call vec_push
.Lpr_scan:
    cmp byte ptr [rsi], 0
    lea rsi, [rsi + 1]
    jne .Lpr_scan
    cmp rsi, r13
    jb .Lpr_argument
    mov rdi, rsp
    xor esi, esi
    mov rcx, [rsp + .Lpr_pos]
    call vec_push
    cmp dword ptr [rsp + .Lpr_mode], 3
    jne .Lpr_input

    # Reserve five words (fd and a 32-byte pathname) after argv's final
    # null for each empty argument. Do not move the vector after this.
    mov rax, [rsp + .Lpr_argv]
    mov r13, [rax]
    lea rbx, [rbx + rbx*4]
    test rbx, rbx
    jz .Lpr_records
.Lpr_reserve:
    mov rdi, rsp
    mov rcx, [rsp + .Lpr_pos]
    call vec_push
    dec rbx
    jnz .Lpr_reserve
.Lpr_records:
    mov rax, [rsp + .Lpr_argv]
    lea rsi, [rax + r13*8 + 16]
    mov [rsp + .Lpr_files], rsi
    mov [rsp + .Lpr_next], rsi
    lea r13, [rax + 24]
.Lpr_record:
    mov rax, [r13]
    test rax, rax
    jz .Lpr_end_files
    cmp byte ptr [rax], 0
    jne .Lpr_advance
    test r15, r15
    jz .Lpr_malformed
    mov rax, [r15]
    sub rax, rbx
    cmp rax, 8
    jb .Lpr_malformed
    sub rax, 8
    cmp rax, [r15 + rbx + 16]
    jb .Lpr_malformed
    lea rdi, [rip + .Lpr_name]
    mov esi, 3              # MFD_CLOEXEC | MFD_ALLOW_SEALING
    mov eax, 319
    syscall
    test rax, rax
    js .Lpr_failed
    mov rdi, [rsp + .Lpr_next]
    mov [rdi], rax
    add qword ptr [rsp + .Lpr_next], 40
    mov rdi, rax
    mov rdx, [r15 + rbx + 16]
    lea rsi, [r15 + rbx + 24]
    lea rbx, [rbx + rdx + 8]
    call .Lwrite_all
    test rax, rax
    js .Lpr_failed
    mov eax, 72             # fcntl(F_ADD_SEALS)
    mov esi, 1033
    mov edx, 15             # SEAL | SHRINK | GROW | WRITE
    syscall
    test rax, rax
    js .Lpr_failed
    mov rsi, [rsp + .Lpr_next]
    dec rsi
    mov byte ptr [rsi], 0
    mov rax, rdi
    call .Ldecimal
    sub rsi, 4
    mov dword ptr [rsi], 0x2f64662f     # /fd/
    mov eax, 39             # getpid
    syscall
    call .Ldecimal
    sub rsi, 6
    mov dword ptr [rsi], 0x6f72702f     # /pro
    mov word ptr [rsi + 4], 0x2f63      # c/
    mov [r13], rsi
.Lpr_advance:
    add r13, 8
    jmp .Lpr_record
.Lpr_malformed:
    mov rbx, -22
    jmp .Lpr_done
.Lpr_end_files:
    test r15, r15
    jz .Lpr_input
    cmp rbx, [r15]
    jne .Lpr_malformed
    xor r15d, r15d          # empty stdin

.Lpr_input:
    call .Lpr_memfd
    test rax, rax
    js .Lpr_failed
    mov [rsp + .Lpr_stdin], rax
    test r15, r15
    jz .Lpr_output
    mov rdi, rax
    mov rdx, [r15]
    lea rsi, [r15 + 16]
    call .Lwrite_all
    test rax, rax
    js .Lpr_failed
    call .Lpr_rewind
    test rax, rax
    js .Lpr_failed
.Lpr_output:
    call .Lpr_memfd
    test rax, rax
    js .Lpr_failed
    mov [rsp + .Lpr_stdout], rax
    cmp dword ptr [rsp + .Lpr_mode], 0
    je .Lpr_pipe_open
    cmp dword ptr [rsp + .Lpr_mode], 3
    je .Lpr_pipe_open
    cmp dword ptr [rsp + .Lpr_mode], 2
    jne .Lpr_quiet
    call .Lpr_memfd
    test rax, rax
    js .Lpr_failed
    mov [rsp + .Lpr_image], rax
    mov rdi, rax
    mov rdx, [r13]
    lea rsi, [r13 + 16]
    call .Lwrite_all
    test rax, rax
    js .Lpr_failed
    jmp .Lpr_pipe_open
.Lpr_quiet:
    call .Lpr_memfd
    test rax, rax
    js .Lpr_failed
    mov [rsp + .Lpr_stderr], rax
.Lpr_pipe_open:
    # At least two memfds exist, so the pipe writer is above fd 2.
    lea rdi, [rsp + .Lpr_pipe]
    mov esi, 0x80000        # O_CLOEXEC
    mov eax, 293            # pipe2
    syscall
    test rax, rax
    js .Lpr_failed
    mov eax, 57             # fork
    syscall
    test rax, rax
    jz .Lpr_child
    mov rbx, rax
    mov edi, [rsp + .Lpr_pipe + 4]
    call .Lpr_close
    test rbx, rbx
    js .Lpr_report_done

.Lpr_wait:
    mov rdi, rbx
    lea rsi, [rsp + .Lpr_status]
    xor edx, edx
    xor r10d, r10d
    mov eax, 61             # wait4
    syscall
    cmp rax, -4             # EINTR
    je .Lpr_wait
    mov rbx, rax
    test rax, rax
    js .Lpr_report_done
.Lpr_report:
    mov edi, [rsp + .Lpr_pipe]
    lea rsi, [rsp + .Lpr_error]
    mov edx, 8
    xor eax, eax            # read
    syscall
    cmp rax, -4
    je .Lpr_report
    mov rbx, rax
    test rax, rax
    jle .Lpr_report_done
    mov rbx, -5             # EIO for an incomplete launch report
    cmp rax, 8
    cmove rbx, [rsp + .Lpr_error]
.Lpr_report_done:
    mov edi, [rsp + .Lpr_pipe]
    call .Lpr_close
    test rbx, rbx
    js .Lpr_done
    mov rdi, [rsp + .Lpr_stderr]
    test rdi, rdi
    js .Lpr_code
    xor esi, esi
    mov edx, 2              # lseek(SEEK_END)
    mov eax, 8
    syscall
    test rax, rax
    js .Lpr_failed
    mov rbx, -4096          # nonempty stderr, outside the negative errno range
    jnz .Lpr_done
.Lpr_code:
    mov ebx, [rsp + .Lpr_status]
    and ebx, 127
    jz .Lpr_exit_code
    add ebx, 256
    jmp .Lpr_collect
.Lpr_exit_code:
    movzx ebx, byte ptr [rsp + .Lpr_status + 1]
.Lpr_collect:
    mov r13, [rsp + .Lpr_stdout]
    mov rdi, r13
    call .Lpr_rewind
    test rax, rax
    js .Lpr_failed
    mov r15, [rsp + .Lpr_pos]
    lea rdi, [rsp + .Lpr_bytes]
    push rbx                # exit status
    xor ebx, ebx
    call .Lread_into
    pop rbx
    test rax, rax
    js .Lpr_failed
    mov rax, [rsp + .Lpr_bytes]
    xchg [r14], rax
    mov [rsp + .Lpr_bytes], rax
    jmp .Lpr_done
.Lpr_failed:
    mov rbx, rax
.Lpr_done:
    mov r13, [rsp + .Lpr_files]
.Lpr_close_files:
    cmp r13, [rsp + .Lpr_next]
    je .Lpr_close_streams
    mov rdi, [r13]
    call .Lpr_close
    add r13, 40
    jmp .Lpr_close_files
.Lpr_close_streams:
    mov rdi, [rsp + .Lpr_image]
    call .Lpr_close
    mov rdi, [rsp + .Lpr_stderr]
    call .Lpr_close
    mov rdi, [rsp + .Lpr_stdout]
    call .Lpr_close
    mov rdi, [rsp + .Lpr_stdin]
    call .Lpr_close
    lea rax, [rsp + .Lpr_bytes]
    call vec_drop
    mov rax, rsp
    call vec_drop
    mov rax, rbx
    add rsp, .Lpr_frame
    pop r15
    pop r14
    pop r13
    pop rbx
    ret

# Only use system calls in the child. execve closes the report pipe.
.Lpr_child:
    push 0
    push 0
    push 0
    push 0
    mov edi, 13             # SIGPIPE
    mov rsi, rsp            # SIG_DFL, empty flags and mask
    xor edx, edx
    mov r10d, 8
    mov eax, 13             # rt_sigaction
    syscall
    add rsp, 32
    test rax, rax
    js .Lpr_child_error
    mov rdi, [rsp + .Lpr_stdin]
    xor esi, esi
    call .Lpr_redirect
    test rax, rax
    js .Lpr_child_error
    mov rdi, [rsp + .Lpr_stdout]
    mov esi, 1
    call .Lpr_redirect
    test rax, rax
    js .Lpr_child_error
    mov rdi, [rsp + .Lpr_stderr]
    test rdi, rdi
    js .Lpr_exec
    mov esi, 2
    call .Lpr_redirect
    test rax, rax
    js .Lpr_child_error
.Lpr_exec:
    mov rax, [r12]
    mov rdx, [r12 + 8]
    lea rdx, [rdx + rax*8 + 8]  # envp follows argv's terminating null
    mov rdi, [rsp + .Lpr_image]
    test rdi, rdi
    js .Lpr_exec_path
    mov r10, rdx
    lea rax, [rip + .Lpr_test]
    push 0
    push rax
    mov rdx, rsp
    lea rsi, [rip + .Lpr_empty]
    mov r8d, 0x1000         # AT_EMPTY_PATH
    mov eax, 322            # execveat
    syscall
    add rsp, 16
    jmp .Lpr_child_error
.Lpr_exec_path:
    mov rsi, [rsp + .Lpr_argv]
    add rsi, 16
    mov rdi, [rsi]
    mov eax, 59             # execve
    syscall
.Lpr_child_error:
    mov [rsp + .Lpr_error], rax
    mov edi, [rsp + .Lpr_pipe + 4]
    lea rsi, [rsp + .Lpr_error]
    mov edx, 8
    call .Lwrite_all
    mov edi, 127
    mov eax, 60
    syscall
    ud2

.Lpr_redirect:
    mov eax, 33             # dup2
    cmp rdi, rsi
    jne .Lpr_duplicate
    mov eax, 72             # fcntl(F_SETFD, 0) clears FD_CLOEXEC
    mov esi, 2
    xor edx, edx
.Lpr_duplicate:
    syscall
    ret
.Lpr_memfd:
    lea rdi, [rip + .Lpr_name]
    mov esi, 1              # MFD_CLOEXEC
    mov eax, 319
    syscall
    ret
.Lpr_name:
    .asciz "xeno"
.Lpr_test:
    .asciz "xeno-test"
.Lpr_empty:
    .asciz ""
.Lpr_rewind:
    xor esi, esi
    xor edx, edx
    mov eax, 8              # lseek(SEEK_SET)
    syscall
    ret
.Lpr_close:
    test rdi, rdi
    js .Lpr_return
    mov eax, 3
    syscall
.Lpr_return:
    ret
