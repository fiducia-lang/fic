This file details the manual modelling of the echo server signalling protocol using UPPAAL. The abstract model is non-trivially deadlock free and also preserves the queue size invariant.
# Models

echo_signalling_full: contains head/tail for queues, loops for processing (to allow interleaving)

echo_signalling_abstract: contains a `int[CAP]` denoting the size of the queue. No loops for processing to reduce state space. This makes the processing phase atomic, but the double check is still a separate location.
# Templates

The echo server consists of 5 PDs: client, copy, Tx virtualizer, Rx virtualizer, and the ethernet driver. The Uppaal model has one template per PD. Additionally, it contains a Channel template to model asynchronous communication between the PDs, and a Device template to interface with the driver.

Each PD pair has two shared queues: an active queue for buffers/packets to be actioned, and a free queue that denotes the available slots for buffers.
## Client

From sddf/examples/echo_server/echo.c

Can be notified by copy for the shared active queue, and TxVirt for the shared free queue. The client receives packets from its respective copier only. 

When notified:
1. While the copy-active queue and the pbuf pool are non-empty, the client:
	1. Dequeues from copy-active
	2. Adds the data to the pbuf pool
	3. Enqueues to copy free (so here, the client assumes responsibility for the buffer). 
    4. If enqueued to copy-free, sets a `notify_rx` flag to notify the copy.
	4. Tries to transmit:
		1. if the tx-client free queue is empty, the client drops the packet by freeing the relevant pbuf. If the TxVirt has signalled the active queue, and there's a previously enqueued buffer in the queue, notify the TxVirt
		2. else, the client dequeues from tx-client free, enqueues into client-tx active and set the `notify_tx` flag

- The `sddf_lwip_maybe_notify()` function for the client notifies the TxVirt of active queues and the copy of free queues. However, the copy never requests a signal for the free queue. Instead, it returns a free buffer to the RxVirt if there are no client-copy free queues. This means that effectively, the client's notify_rx path only triggers once during init, and then setting `notify_rx = true` in `interface_free_buffer()` ([:270](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L270)) is redundant.

- Similarly, the client never signal_requests the TxVirt for free buffers, so the TxVirt will not notify the client of free buffers after init.

## Tx Virtualizer

Referenced from sddf/network/components/virt_tx.c

- Is notified of either the driver having free buffers or the client having active buffers.
- tx_return:
	- Returns free buffers from the eth_tx_free queue to the tx_cli_free queue
	- Notifies the client
	- Signals the eth_tx_free queue once empty

- tx_provide:
	- Provides active buffers from cli_tx_active to tx_eth_active
	- Notifies the eth driver
	- signals the cli_tx_active queue once empty

## Copy

Referenced from sddf/network/components/copy.c

- Copies packets from the rx_cpy_active into cpy_cli_active, when notified by the RxVirt.

- if the client has no free buffers, or the cpy_cli_active queue is already full, the copy drops the packet and returns a free buffer to the RxVirt.

- Notifies the client about the shared active queue and the RxVirt about the shared free queue.

## Rx Virtualizer

Referenced from sddf/network/components/virt_rx.c

- Notified when the driver has enqueued active buffers or the client has enqueued free buffers into the respective shared queues.

- rx_return:
	- Moves buffers from eth_rx_active to rx_cpy_active
	- Notifies the copy
	- Signals the driver once eth_rx_active is empty

- rx_provide:
	- Moves buffers from cpy_rx_free to rx_eth_free
	- Notifies the driver
	- Signals the copy once cpy_rx_free is empty

## Ethernet Driver

Referenced from sddf/drivers/network/virtio/common/ethernet.c. The driver is notified by TxVirt enqueueing active buffers, RxVirt enqueueing free buffers, or a device IRQ

- TxVirt, tx_provide:
	- Removes a buffer from tx_eth_active and enqueues into virtio_tx_avail
	- Notifies the device
	- Signals the TxVirt once tx_eth_active is empty

- RxVirt, rx_provide:
	- Moves buffers from rx_eth_free to virtio_rx_avail
	- Notifies the device
	- Signals the RxVirt once rx_eth_free is empty

- IRQ (`handle_irq`):

	- tx_return:

		- Removes a buffer from virtio_tx_used (buffers used/processed by virtio) and enqueues into eth_tx_free
		- Notifies the TxVirt

	- tx_provide: same as tx_provide above. The model reuses the same states and has a flag for control to flow to rx_return instead of idle in the case of an IRQ.

	- rx_return:
		- Moves buffers from virtio_rx_used to eth_rx_active
		- Notifies the RxVirt

## Device

The device is notified by the driver when:

- the driver has enqueued to virtio_tx_avail (the previously sent data has been echoed). The device moves buffers from virtio_tx_avail to virtio_tx_used, indicating that the driver can reuse those buffers.
- the driver has enqueued to virtio_rx_avail (free buffers for the device to send new data). 

The device has a separate transition to move buffers from virtio_rx_avail to virtio_rx_used and to send an IRQ to the driver. An IRQ can be raised by the device if it has enqueued to virtio_tx_used or to virtio_rx_used.

# Assumptions, simplifications, design decisions

## Channel design

The sddf system specification considers a common channel between a PD pair to send notifications regarding their shared active and free queues. For the corresponding UPPAAL model, the channel guard for the send synchronization must account for both the free and active queue being modified. This means that a PD can send a notification then receive its own notification, preventing its neighbour from ever waking up.

Thus, the model contains **2 channels per PD pair, 1 per shared queue**. Guards are used in conjunction with notified flags for each queue to prevent a PD from acting on its own notification.

## Inits and data structures

The shared queue is modelled as a struct consisting of:

- `int[0, capacity] head, tail` : (full model) head and tail indices to derive queue emptiness/fullness
- `int[0, capacity] size` : (abstract model) the size of the queue, instead of separate head and tail indices
- `bool signalled` : flag for whether the consumer of the shared queue has raised a signal_request

The signal request, cancel, and require functions are similar to the implementation in include/sddf/network/queue.h.

The queues are initialized so that the system has work to start with (all virtio queues begin empty). All queues (except client-copy free for the reasons mentioned above) are signalled so that a PD enqueuing to a queue isn't blocked due to lack of a signal_request from the consumer.

| Idx | Queue                | Empty/Full | Signalled? | Notified? |
| --- | -------------------- | ---------- | ---------- | --------- |
| 0   | txvirt_eth_active    | empty      | by driver  | no        |
| 1   | eth_txvirt_free      | empty      | yes        | no        |
| 2   | eth_rxvirt_active    | empty      | yes        | no        |
| 3   | rxvirt_eth_free      | full       | by driver  | by RxVirt |
| 4   | client_txvirt_active | empty      | by TxVirt  | no        |
| 5   | txvirt_client_free   | full       | yes        | no        |
| 6   | rxvirt_copy_active   | empty      | yes        | no        |
| 7   | copy_rxvirt_free     | empty      | yes        | no        |
| 8   | copy_client_active   | empty      | yes        | no        |
| 9   | client_copy_free     | full       | yes        | by client |

All queues on the device side begin empty.

Only two free queues need to be initially full for the system to not deadlock: txvirt_client_free and client_copy_free. The rxvirt_eth_free buffers provided by the RxVirt are sent to virtio_rx_avail for the device to enqueue active data into. All queues are signalled by zero-initialization, but txvirt_eth_active,  rxvirt_eth_free, and client_txvirt_active are also signalled during init, specifically by the PDs mentioned above. 

To ensure that the system never runs out of work to do, the device consumes a virtio_rx_avail buffer  if possible, and sends an IRQ to the driver.
## Simplified initialization

For state-space-conservation reasons, data structures were condensed, and the PD inits were condensed as much as possible into one function, instead of using multiple separate locations. 

1. The queue is currently modelled as a size instead of head and tail. The head/tail model required fullness checks as guards to avoid overflows (which would falsely show the queue to be empty). This model does not show runtime errors when it has the same empty/full checks as the implementation. This might indirectly show that the queues never overflow.

2. The copy never signals the client-copy free queue, so the client's maybe_notify() function only triggers during init. This is modelled by directly setting the notified flags instead of having a separate notification path at init.

3. TxVirt performs tx_provide on init. If the client has enqueued to the active queue, it moves them to the driver's active queue and notifies the driver. I've assumed that the client-tx-active queue begins empty. In this case, tx_provide() effectively only signals the client-tx-active queue, which is directly set during init. This behaviour could've been included by having a selection on the size of the client-tx-active queue, but was avoided to reduce non-determinism to conserve state space.

4. Similarly, the driver checks its shared queues with the TxVirt and RxVirt during init. rx_provide() moves free buffers from the RxVirt queue to virtio_rx_avail.  tx_provide() sends active buffers from the TxVirt queue to virtio_tx_avail. Here, I assume that the TxVirt active queue is empty. However, the RxVirt free queue is full, and the RxVirt notifies the driver, which in turn provides those buffers to the device.

5. Inits are performed in one function instead of separate ones to reduce locations (thus PDs are always init in one order). Several locations are committed, which further reduces interleaving possibilities. However, all double check locations are uncommitted, allowing the double check logic to be verified under interleaving.

## For the full model

1. The TxVirt-Driver-RxVirt path in the implementation does not have separate client-specific memory regions. Instead, the packet header/buffer offset is used to determine which client it is from/for. However, the uppaal model has a separate channel for each client. This channel variable is carried around by all PDs so that each client only receives the buffers intended for it.

 2. Fullness checks are added for every enqueue/dequeue operation to prevent overflows/out of bounds errors. Although the total size of all active and free queues is constant, a shared queue pair can both be full at the same time. Eg:

	The copy has just sent buffers to the client. The rx_copy_active queue is empty, and the copy_rx_free queue is full. The RxVirt is notified by the driver of incoming buffers. It then processes the eth_rx_active queue, filling up the rx_copy_active queue. If the copy tries to transfer buffers between its rx_active and rx_free queue, it will cause an overflow. 
	
This doesn't cause the empty/full checks to break in the C implementation, but does in the model.

3. In general, I've only consider valid packets/buffers. The implementation has checks for invalid client buffers/offsets which result in the PD directly returning free buffers to the producer of the shared queue (for example, virt_tx.c lines 50-67: TxVirt returns free buffers to the client instead of enqueuing invalid data into the txvirt_eth_active queue).

Such early returns are only modelled if the queue state prevents enqueueing of active buffers (such as in queues rxvirt_cpy_active, cpy_client_active, where the consumer immediately returns free buffers to the producer if it's unable to enqueue those buffers into the shared free queue with its other neighbour).

I have also not added the case where the RxVirt has to handle broadcast packets from the driver.

## Consequences of an untimed model

1. One of the intentions of the signalling protocol is to avoid duplicate signalling, such as when a consumer has been notified previously but not scheduled yet. The producer must not re-notify the consumer in this case. In the UPPAAL model, the producer sends a notification to the Channel template, which in turn sets a notified flag on the queue channel. The Channel only sends a notification to the consumer if this flag is set. Due to this async modelling, the producer can notify any number of times, but only one notification will be sent to the consumer. 
   Ideally we have a has_notified flag on the producer side too, so that the producer skips notifying if the consumer hasn't yet acted on their previous notification. Unfortunately, that led to a significant increase in state space. Thus, those flags were removed, with the understanding that even though the producer can send a notification multiple times, the channel will only signal the consumer once (thus avoiding multiple sent notifications where the consumer has nothing to do).

2. Adding priorities to PDs causes starvation and livelocks. In UPPAAL, a higher priority transition *must* be taken over a lower one, thus lower priority PDs are starved. This could be fixed by adding budgets and periods and forcing a lower priority PD to be notified after a certain time has elapsed. 
   
   Without timing, it is possible to have a partially prioritized model. For example, the device->driver IRQ channel can be prioritized over all other channels. This prevents starvation since all PDs still have the same priority, while also reducing the state space significantly. UPPAAL cannot verify deadlock freedom on models with priorities, however, other properties (like the invariance of the sum of queue sizes) were verified using this reduced model. 

# Queries

- Deadlock freedom, `A[] !deadlock`: verified on the abstract model with 1 client and a queue capacity of 1. 
Verifyta stats:
    ```
    -- States stored : 716,527,166 states
    -- States explored : 800,607,829 states
    -- CPU user time used : 6329942 ms (~1hr, 45 mins)
    -- Virtual memory used : 112774060 KiB
    -- Resident memory used : 70872876 KiB
    ```
Deadlock freedom for multiple clients and larger queues have not yet been verified. Previous attempts have led to state space explosion.

- Queue size invariant, `A[] !Channel.not_init imply get_queue_size() == 3`: verified on the abstract model. The `!Channel.not_init` is required because queue sizes are set in an update at the Channel's `Init` location, following which it unsets the `not_init` flag.

- Liveness: All properties of the type `A<> <shared_queue>.size > 0` failed, because UPPAAL includes unfair traces, and the model has loops. The only queues that did satisfy this property were the ones filled at init. For similar reasons, all leads-to properties were unsatisfied. Eg: `Copy.DoCopy --> Client.CliReceive` states: starting from when the copy is in the DoCopy location (in which it sends a buffer to the client and notifies it), the client will eventually be in the CliReceive location (in which it processes the buffer). Only weak properties like `E<> <shared_queue>.size > 0` and `E<> Channel.notified[<queue>] == 1` were able to be satisfied.

# TODO

1. Verify secure operation with multiple clients using queries while having a manageable state space (only manual checks have been done so far).