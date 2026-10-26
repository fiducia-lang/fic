#include <microkit.h>
#include "drv.h"

/* A separate driver that signals a channel behind the .fi's back. */
int drv_kick(void) {
    microkit_notify(1);
    return 0;
}
