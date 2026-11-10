/* Each echo client's identity, which net_virt_rx routes by. */
#ifndef CLIENT_H
#define CLIENT_H

#define CLIENTS 2
#define CLIENT_MACS { { 0x52, 0x54, 0x01, 0x00, 0x00, 0x10 }, { 0x52, 0x54, 0x01, 0x00, 0x00, 0x11 } }
#define CLIENT_IPS { { 10, 0, 7, 10 }, { 10, 0, 7, 11 } }
#define ECHO_PORT 7

#endif
