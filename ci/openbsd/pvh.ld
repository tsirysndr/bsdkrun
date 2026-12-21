ENTRY(start)
PHDRS { boot PT_LOAD FLAGS(7); note PT_NOTE FLAGS(4); kernel PT_LOAD FLAGS(7); }
SECTIONS { . = 0x200000; .text : { *(.text) } :boot
.note : { *(.note.Xen) } :boot :note
. = 0x1000000; .guest : { *(.guest) } :kernel
/DISCARD/ : { *(.note.gnu.property) *(.comment) *(.note.GNU-stack) } }
