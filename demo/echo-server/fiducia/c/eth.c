/*
 * The virtio-net device, adapted from sDDF's driver
 * (drivers/network/virtio/common/ethernet.c, Copyright 2025, UNSW,
 * SPDX-License-Identifier: BSD-2-Clause): its rx_provide, rx_return,
 * tx_provide and tx_return, one descriptor per call. The sDDF queues those
 * loops drain are fic's channels; the program moves the descriptors.
 */
#include <stdbool.h>
#include <stdint.h>

#include <os/sddf.h>
#include <sddf/network/constants.h>
#include <sddf/resources/device.h>
#include <sddf/util/ialloc.h>
#include <sddf/util/printf.h>
#include <sddf/util/util.h>
#include <sddf/virtio/feature.h>
#include <sddf/virtio/queue.h>
#include <sddf/virtio/transport/common.h>

#include "drivers/network/virtio/common/ethernet.h"

#include "eth.h"

/* sDDF's library sources this driver uses, compiled with it. */
#include "util/assert.c"
#include "util/printf.c"
#include "virtio/transport/mmio.c"

/* sDDF's printf writes through _sddf_putchar; here it goes to filib, so the
 * driver's lines carry the PD's name as dbg's do, not to the kernel's debug
 * console directly (sDDF's util/putchar_debug.c). fic generates no header
 * for filib's printers yet (#565). */
void fi_dbg_str(const uint8_t *s, size_t len);
void fi_dbg_end(void);

void _sddf_putchar(char c)
{
    if (c == '\n') {
        fi_dbg_end();
    } else {
        fi_dbg_str((const uint8_t *)&c, 1);
    }
}

#define RX_COUNT 512
#define TX_COUNT 512
/* Each of the four ring regions (echo_server.fis). */
#define HW_REGION_SIZE (0x200000)

/* QEMU virt's virtio-mmio slots are 0x200 apart in the window. */
#define SLOTS 8
#define SLOT_SIZE 0x200

static device_resources_t resources = {
    .magic = { 's', 'D', 'D', 'F', 0x1 },
    .num_regions = 1,
};

static virtio_device_handle_t dev;

static struct virtq rx_virtq;
static struct virtq tx_virtq;
static uint16_t rx_last_seen_used;
static uint16_t tx_last_seen_used;

static uintptr_t virtio_net_tx_headers_paddr;
static uintptr_t virtio_net_rx_headers_paddr;
static virtio_net_hdr_t *virtio_net_tx_headers;

static ialloc_t rx_ialloc_desc;
static uint32_t rx_descriptors[RX_COUNT];
static ialloc_t tx_ialloc_desc;
static uint32_t tx_descriptors[TX_COUNT];

static int rx_last_desc_idx;
static int tx_last_desc_idx;

/* The slot holding a virtio-net device, as resources' region 0. */
static bool probe(uintptr_t regs)
{
    for (int slot = 0; slot < SLOTS; slot++) {
        resources.regions[0].region.vaddr = (void *)(regs + SLOT_SIZE * slot);
        if (virtio_transport_probe(&resources, &dev, VIRTIO_DEVICE_ID_NET)) {
            return true;
        }
    }
    return false;
}

bool eth_setup(uintptr_t regs, uintptr_t rx_avail, uintptr_t rx_avail_io, uintptr_t rx_used, uintptr_t rx_used_io,
               uintptr_t tx_avail, uintptr_t tx_avail_io, uintptr_t tx_used, uintptr_t tx_used_io)
{
    if (!probe(regs)) {
        LOG_DRIVER_ERR("no virtio-net device\n");
        return false;
    }
    ialloc_init(&rx_ialloc_desc, rx_descriptors, RX_COUNT);
    ialloc_init(&tx_ialloc_desc, tx_descriptors, TX_COUNT);

    virtio_transport_set_status(&dev, 0);
    virtio_transport_set_status(&dev, VIRTIO_DEVICE_STATUS_ACKNOWLEDGE);
    virtio_transport_set_status(&dev, VIRTIO_DEVICE_STATUS_DRIVER);

    virtio_transport_set_driver_features(&dev, 0, VIRTIO_NET_F_MAC);
    virtio_transport_set_driver_features(&dev, 1, VIRTIO_F_VERSION_1);

    virtio_transport_set_status(&dev, VIRTIO_DEVICE_STATUS_FEATURES_OK);
    if (!(virtio_transport_get_status(&dev) & VIRTIO_DEVICE_STATUS_FEATURES_OK)) {
        LOG_DRIVER_ERR("device status features is not OK!\n");
        return false;
    }

    volatile virtio_net_config_t *config = (virtio_net_config_t *)virtio_transport_get_device_config(&dev);

    /* An avail region: the descriptor table, then the avail ring; the tx
     * one then has the virtio-net headers the driver writes. A used region:
     * the used ring; the rx one then has the headers the NIC writes. A
     * header is found by its descriptor's index, so there is one a
     * descriptor. */
    size_t rx_avail_off = ALIGN(16 * RX_COUNT, 2);
    size_t tx_avail_off = ALIGN(16 * TX_COUNT, 2);
    size_t tx_headers_off = ALIGN(tx_avail_off + (6 + 2 * TX_COUNT), 2);
    size_t rx_headers_off = ALIGN(6 + 8 * RX_COUNT, 2);
    assert(rx_avail_off + (6 + 2 * RX_COUNT) <= HW_REGION_SIZE);
    assert(rx_headers_off + RX_COUNT * sizeof(virtio_net_hdr_t) <= HW_REGION_SIZE);
    assert(tx_headers_off + TX_COUNT * sizeof(virtio_net_hdr_t) <= HW_REGION_SIZE);
    assert(6 + 8 * TX_COUNT <= HW_REGION_SIZE);

    rx_virtq.num = RX_COUNT;
    rx_virtq.desc = (struct virtq_desc *)rx_avail;
    rx_virtq.avail = (struct virtq_avail *)(rx_avail + rx_avail_off);
    rx_virtq.used = (struct virtq_used *)rx_used;

    tx_virtq.num = TX_COUNT;
    tx_virtq.desc = (struct virtq_desc *)tx_avail;
    tx_virtq.avail = (struct virtq_avail *)(tx_avail + tx_avail_off);
    tx_virtq.used = (struct virtq_used *)tx_used;

    virtio_net_tx_headers = (virtio_net_hdr_t *)(tx_avail + tx_headers_off);
    virtio_net_tx_headers_paddr = tx_avail_io + tx_headers_off;
    virtio_net_rx_headers_paddr = rx_used_io + rx_headers_off;

    assert(virtio_transport_queue_setup(&dev, VIRTIO_NET_RX_QUEUE, RX_COUNT, rx_avail_io,
                                        rx_avail_io + rx_avail_off, rx_used_io));
    assert(virtio_transport_queue_setup(&dev, VIRTIO_NET_TX_QUEUE, TX_COUNT, tx_avail_io,
                                        tx_avail_io + tx_avail_off, tx_used_io));

    config->mac[0] = 0x52;
    config->mac[1] = 0x54;
    config->mac[2] = 0x01;
    config->mac[3] = 0x00;
    config->mac[4] = 0x00;
    config->mac[5] = 0x07;

    virtio_transport_set_status(&dev, VIRTIO_DEVICE_STATUS_DRIVER_OK);
    virtio_transport_write_isr(&dev, VIRTIO_IRQ_VQUEUE);
    return true;
}

void eth_ack_isr(void)
{
    uint32_t irq_status = virtio_transport_read_isr(&dev);
    if (irq_status & VIRTIO_IRQ_VQUEUE) {
        virtio_transport_write_isr(&dev, VIRTIO_IRQ_VQUEUE);
    }
    if (irq_status & VIRTIO_IRQ_CONFIG) {
        LOG_DRIVER_ERR("unexpected change in configuration %u\n", irq_status);
    }
}

/* sDDF's !virtio_avail_full_rx: a buffer takes two descriptors. */
bool eth_rx_room(void)
{
    return rx_last_desc_idx + 2 <= (int)rx_virtq.num;
}

bool eth_tx_room(void)
{
    return tx_last_desc_idx + 2 <= (int)tx_virtq.num;
}

void eth_rx_put(struct Buf b)
{
    assert(eth_rx_room());
    uint32_t hdr_desc_idx = -1;
    int err = ialloc_alloc(&rx_ialloc_desc, &hdr_desc_idx);
    assert(!err && hdr_desc_idx != -1);
    uint32_t pkt_desc_idx = -1;
    err = ialloc_alloc(&rx_ialloc_desc, &pkt_desc_idx);
    assert(!err && pkt_desc_idx != -1);

    rx_virtq.desc[hdr_desc_idx].addr = virtio_net_rx_headers_paddr + (hdr_desc_idx * sizeof(virtio_net_hdr_t));
    rx_virtq.desc[hdr_desc_idx].len = sizeof(virtio_net_hdr_t);
    rx_virtq.desc[hdr_desc_idx].next = pkt_desc_idx;
    rx_virtq.desc[hdr_desc_idx].flags = VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE;
    rx_virtq.desc[pkt_desc_idx].addr = b.io_or_offset;
    rx_virtq.desc[pkt_desc_idx].len = NET_BUFFER_SIZE;
    rx_virtq.desc[pkt_desc_idx].flags = VIRTQ_DESC_F_WRITE;
    rx_virtq.avail->ring[rx_virtq.avail->idx % rx_virtq.num] = hdr_desc_idx;
    rx_virtq.avail->idx++;
    rx_last_desc_idx += 2;

    virtio_transport_queue_notify(&dev, VIRTIO_NET_RX_QUEUE);
}

void eth_tx_put(struct Buf b)
{
    assert(eth_tx_room());
    uint32_t hdr_desc_idx = -1;
    int err = ialloc_alloc(&tx_ialloc_desc, &hdr_desc_idx);
    assert(!err && hdr_desc_idx != -1);
    uint32_t pkt_desc_idx = -1;
    err = ialloc_alloc(&tx_ialloc_desc, &pkt_desc_idx);
    assert(!err && pkt_desc_idx != -1);
    tx_virtq.avail->ring[tx_virtq.avail->idx % tx_virtq.num] = hdr_desc_idx;

    virtio_net_hdr_t *hdr = &virtio_net_tx_headers[hdr_desc_idx];
    hdr->flags = 0;
    hdr->gso_type = VIRTIO_NET_HDR_GSO_NONE;
    hdr->hdr_len = 0;
    hdr->gso_size = 0;
    hdr->csum_start = 0;
    hdr->csum_offset = 0;
    tx_virtq.desc[hdr_desc_idx].addr = virtio_net_tx_headers_paddr + (hdr_desc_idx * sizeof(virtio_net_hdr_t));
    tx_virtq.desc[hdr_desc_idx].len = sizeof(virtio_net_hdr_t);
    tx_virtq.desc[hdr_desc_idx].next = pkt_desc_idx;
    tx_virtq.desc[hdr_desc_idx].flags = VIRTQ_DESC_F_NEXT;
    tx_virtq.desc[pkt_desc_idx].addr = b.io_or_offset;
    tx_virtq.desc[pkt_desc_idx].len = b.len;
    tx_virtq.desc[pkt_desc_idx].flags = 0;

    tx_virtq.avail->idx++;
    tx_last_desc_idx += 2;

    virtio_transport_queue_notify(&dev, VIRTIO_NET_TX_QUEUE);
}

bool eth_rx_done(void)
{
    return rx_last_seen_used != rx_virtq.used->idx;
}

bool eth_tx_done(void)
{
    return tx_last_seen_used != tx_virtq.used->idx;
}

struct Buf eth_rx_take(void)
{
    struct virtq_used_elem hdr_used = rx_virtq.used->ring[rx_last_seen_used % rx_virtq.num];
    assert(rx_virtq.desc[hdr_used.id].flags & VIRTQ_DESC_F_NEXT);
    struct virtq_desc virtio_hdr = rx_virtq.desc[hdr_used.id];
    struct virtq_desc pkt = rx_virtq.desc[virtio_hdr.next % rx_virtq.num];
    assert(!(pkt.flags & VIRTQ_DESC_F_NEXT));

    /* The used length counts the virtio-net header too. */
    struct Buf b = { .io_or_offset = pkt.addr, .len = (uint16_t)(hdr_used.len - virtio_hdr.len) };

    int err = ialloc_free(&rx_ialloc_desc, hdr_used.id);
    assert(!err);
    err = ialloc_free(&rx_ialloc_desc, virtio_hdr.next);
    assert(!err);
    rx_last_desc_idx -= 2;
    rx_last_seen_used++;
    return b;
}

struct Buf eth_tx_take(void)
{
    struct virtq_used_elem hdr_used = tx_virtq.used->ring[tx_last_seen_used % tx_virtq.num];
    assert(tx_virtq.desc[hdr_used.id].flags & VIRTQ_DESC_F_NEXT);
    struct virtq_desc pkt = tx_virtq.desc[tx_virtq.desc[hdr_used.id].next % tx_virtq.num];
    assert(!(pkt.flags & VIRTQ_DESC_F_NEXT));

    struct Buf b = { .io_or_offset = pkt.addr };

    int err = ialloc_free(&tx_ialloc_desc, hdr_used.id);
    assert(!err);
    err = ialloc_free(&tx_ialloc_desc, tx_virtq.desc[hdr_used.id].next);
    assert(!err);
    tx_last_desc_idx -= 2;
    tx_last_seen_used++;
    return b;
}
