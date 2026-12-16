/* SPDX-License-Identifier: MIT
 * wyrmyon-link-udp: a wormhole code links programs that speak UDP (crates/link-udp).
 *
 * The host's program listens on a local UDP port and calls wyrmyon_udp_host with it; it shows the code
 * (wyrmyon_udp_code) to the other players. A follower calls wyrmyon_udp_join with the code, waits for
 * wyrmyon_udp_status to say linked, then sends to and receives from 127.0.0.1:wyrmyon_udp_port(). Datagrams cross
 * unchanged, encrypted, directly between the machines when their routers let them, through a relay otherwise.
 * Every function may be called from any thread. Strings are UTF-8, NUL-terminated. */
#ifndef WYRMYON_LINK_UDP_H
#define WYRMYON_LINK_UDP_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct WyrmyonUdpBridge WyrmyonUdpBridge;

/* `appid`: the app's mailbox namespace ("example.org/game"); `app`: its offer, which both sides must share
 * ("game-netplay-v1"). Null on failure. */
WyrmyonUdpBridge *wyrmyon_udp_host(const char *appid, const char *app, uint16_t port);
WyrmyonUdpBridge *wyrmyon_udp_join(const char *appid, const char *app, const char *code, char *error,
                                   size_t capacity);
size_t wyrmyon_udp_code(const WyrmyonUdpBridge *bridge, char *out, size_t capacity);
uint16_t wyrmyon_udp_port(const WyrmyonUdpBridge *bridge);
/* 0 waiting, 1 linked, -1 ended (text says why). */
int wyrmyon_udp_status(const WyrmyonUdpBridge *bridge, int *linked, int *relayed, char *text, size_t capacity);
void wyrmyon_udp_close(WyrmyonUdpBridge *bridge);

#ifdef __cplusplus
}
#endif

#endif
