#ifndef PD_DEVICE_H
#define PD_DEVICE_H

#include <stdbool.h>
#include <stdint.h>
#include "gen/types.h"

void init_device(void);
void device_notified(void);
void process_bufs(void);

#endif