#include "c/testbar.h"
#include "c/baz.h"
#include <microkit.h>
#include "c/util.h"

extern uintptr_t int_store_vaddr;

void bar_lookup() {
    int x = *(int *)int_store_vaddr;
    microkit_dbg_puts("bar found: \n");
    put16(x);
    microkit_dbg_puts("\n");
}

void bar_three() {
    bar_lookup();
    int bar_x = triple_val(*(int *)int_store_vaddr);
    *(int *)int_store_vaddr = bar_x;
    int *p = (int *)int_store_vaddr;
    microkit_dbg_puts("bar tripled: \n");
    put16(bar_x);
    microkit_dbg_puts("\n");
}

uint8_t bar_three_c(uint8_t a) {
    int bar_x = triple_val(a);
    microkit_dbg_puts("bar tripled: \n");
    put16(bar_x);
    microkit_dbg_puts("\n");
    return bar_x;
}

