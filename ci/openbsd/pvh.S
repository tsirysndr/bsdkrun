.section .text
.code32
.globl start
start:
 cli
 cld
 mov $0x98000,%esp
 # PVH provides a physical start_info pointer in EBX.
 cmpl $0x336ec578,(%ebx)
 jne halt
 # libkrun publishes its Intel MP table at 0x9fc00 without a PC BIOS.
 # Point the BIOS data area at it for OpenBSD's mpbios discovery.
 # Some PVH libkrun versions leave the base entry count zero. Walk
 # the firmware records within the reserved 1 KiB and repair its checksum.
 cmpl $0x5f504d5f,0x9fc00       # "_MP_"
 jne halt
 mov 0x9fc04,%edx
 cmp $0x9fc10,%edx
 jne halt
 cmpl $0x504d4350,(%edx)        # "PCMP"
 jne halt
 cmpw $0,34(%edx)
 jne mp_ready
 movzwl 4(%edx),%ebp
 cmp $1008,%ebp
 ja halt
 add %edx,%ebp
 lea 44(%edx),%esi
 xor %ecx,%ecx
mp_entry:
 cmp %ebp,%esi
 je mp_counted
 ja halt
 movzbl (%esi),%eax
 cmp $4,%eax
 ja halt
 test %eax,%eax
 jnz mp_short
 add $12,%esi
mp_short:
 add $8,%esi
 inc %ecx
 jmp mp_entry
mp_counted:
 mov %cx,34(%edx)
 sub %cl,7(%edx)
 sub %ch,7(%edx)
mp_ready:
 movw $0x9fc0,0x40e
 movw $639,0x413
 mov 40(%ebx),%esi
 mov 48(%ebx),%ebp
 cmp $32,%ebp
 ja halt
 mov $maps+20,%edi
# Reserve the PC I/O hole. OpenBSD truncates a RAM range that spans it.
more:
 test %ebp,%ebp
 jz finish
 cmpl $0,(%esi)
 jne copy
 cmpl $0,4(%esi)
 jne copy
 cmpl $0x100000,8(%esi)
 jbe halt
 movl $0x100000,(%edi)
 movl $0,4(%edi)
 mov 8(%esi),%eax
 sub $0x100000,%eax
 mov %eax,8(%edi)
 mov 12(%esi),%eax
 mov %eax,12(%edi)
 mov 16(%esi),%eax
 mov %eax,16(%edi)
 add $20,%edi
 add $24,%esi
 dec %ebp
 jmp more
copy:
 mov $5,%ecx
 rep movsl
 add $4,%esi
 dec %ebp
 jmp more
# Supply the eight arguments expected by the legacy amd64 /boot entry.
finish:
 push $args
 push $args_end-args
 push $0xa0000
 push $0
 push $0
 push $14
 push $0
 push $0
 mov $0x1001000,%eax
 call *%eax
halt: hlt
 jmp halt
.align 4
args:
.long 5,44,0,0x800,115200
.quad 0x3f8
.long 1843200,0,1,0
.long 0,map_end-(maps-12),0
maps: .quad 0,0x9fc00
.long 1
.space 33*20
map_end: .long -1,12,0
args_end:
.section .note.Xen,"a",@note
.align 4
.long 4,4,18
.asciz "Xen"
.long start
.section .guest,"awx"
.incbin "kernel.bin"
