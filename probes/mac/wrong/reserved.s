; Writes to the register that macOS keeps for itself, as a whole and to its lower half.
.globl _reserved
_reserved:
    mov x18, #1
    mov w18, #1
    ret
