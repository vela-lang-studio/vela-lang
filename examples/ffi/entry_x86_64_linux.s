.text
.globl _start
_start:
    mov $17, %edi
    mov $25, %esi
    call v_add
    xor %edi, %edi
    cmp $42, %rax
    setne %dil
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
