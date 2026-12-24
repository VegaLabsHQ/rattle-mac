; Multiplies matrices with an instruction that the M2 was the first to have.
.arch_extension i8mm
.globl _newer
_newer:
    smmla v0.4s, v1.16b, v2.16b
    ret
