#include "probe_drv.h"

#include <microkit.h>

#include "virtio_net.h"

/* Loader-patched mapping symbols (defined in the generated PD unit;
 * `_paddr` is patched only when declared, so it's defined here). */
extern uintptr_t virtio_window_vaddr;
extern uintptr_t dma_vaddr;
uintptr_t dma_paddr;

static char hexchar(unsigned v)
{
    return v < 10 ? (char)('0' + v) : (char)('a' - 10 + v);
}

static void put_u16_hex(uint16_t x)
{
    char b[7] = {'0', 'x'};
    for (unsigned i = 0; i < 4; i++) {
        b[2 + i] = hexchar((x >> (12 - 4 * i)) & 0xf);
    }
    b[6] = 0;
    microkit_dbg_puts(b);
}

static uint8_t frame[VIRTIO_NET_BUF_SIZE];

void probe_setup(void)
{
    int slot = virtio_net_scan(virtio_window_vaddr, 0);
    microkit_dbg_puts("probe: net device at slot ");
    put_u16_hex((uint16_t)slot);
    microkit_dbg_puts("\n");
    if (slot < 0) {
        microkit_dbg_puts("probe: FAIL no virtio-net device\n");
        return;
    }
    int rc = virtio_net_init(virtio_window_vaddr + 0x200u * (unsigned)slot, dma_vaddr, dma_paddr);
    microkit_dbg_puts(rc == 0 ? "probe: virtio-net up\n" : "probe: FAIL init\n");
    if (rc != 0) {
        put_u16_hex((uint16_t)(-rc));
        microkit_dbg_puts(" (init error code)\n");
        return;
    }

    microkit_dbg_puts("probe: dma_paddr=");
    put_u16_hex((uint16_t)(dma_paddr >> 16));
    put_u16_hex((uint16_t)dma_paddr);
    microkit_dbg_puts(" dma_vaddr=");
    put_u16_hex((uint16_t)(dma_vaddr >> 16));
    put_u16_hex((uint16_t)dma_vaddr);
    microkit_dbg_puts("\n");

    /* TX-direction smoke test: announce ourselves to the host. */
    for (unsigned i = 0; i < 60; i++) {
        frame[i] = (uint8_t)i;
    }
    virtio_net_tx(frame, 60);
    microkit_dbg_puts("probe: hello frame queued\n");
}

void probe_poll(void)
{
    uint32_t st = virtio_net_ack();
    microkit_dbg_puts("probe: irq status=");
    put_u16_hex((uint16_t)st);
    microkit_dbg_puts("\n");
    uint16_t len;
    while (virtio_net_rx(frame, &len)) {
        microkit_dbg_puts("probe: rx len=");
        put_u16_hex(len);
        microkit_dbg_puts(" — echoing\n");
        virtio_net_tx(frame, len);
    }
}
