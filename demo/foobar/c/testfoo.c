#include "c/testfoo.h"
#include <microkit.h>
#include "c/baz.h"
#include "c/util.h"

extern uintptr_t int_store_vaddr;

void foo_store_val(int val) {
    microkit_dbg_puts("foo got: \n");
    put16(val);
    microkit_dbg_puts("\n");

    *(int *)int_store_vaddr = val;
    int *p = (int *)int_store_vaddr;
    microkit_dbg_puts("foo stored: \n");
    put16(*p);
    microkit_dbg_puts("\n");
}

void foo_lookup() {
    int x = *(int *)int_store_vaddr;
    microkit_dbg_puts("foo found: \n");
    put16(x);
    microkit_dbg_puts("\n");
}

void foo_two() {
    foo_lookup();
    int foo_x = double_val(*(int *)int_store_vaddr);
    *(int *)int_store_vaddr = foo_x;
    int *p = (int *)int_store_vaddr;
    microkit_dbg_puts("foo doubled: \n");
    put16(foo_x);
    microkit_dbg_puts("\n");
}

int64_t foo_two_c(int64_t a) {
    microkit_dbg_puts("foo got: \n");
    put16(a);
    microkit_dbg_puts("\n");
    int foo_x = double_val(a);
    microkit_dbg_puts("foo doubled: \n");
    put16(foo_x);
    microkit_dbg_puts("\n");
    return foo_x;
}
