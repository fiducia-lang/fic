#include "req.h"

struct Req req_make(void)
{
    struct Req r = {.a = -7, .b = 1234567890123, .c = 1, .d = 2, .e = 3, .f = 4};
    return r;
}
