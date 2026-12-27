package io.anixops.net.platform

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

/**
 * The router's address among a network's default-route [gateways], IPv4 first, without a zone; null without one. A
 * route that needs no gateway (the unspecified address) and a link-local IPv6 gateway, which cannot be used without
 * its zone, are skipped.
 */
fun routerAddress(gateways: List<InetAddress?>): String? = gateways
    .filterNotNull()
    .filterNot { it.isAnyLocalAddress || (it is Inet6Address && it.isLinkLocalAddress) }
    .sortedBy { if (it is Inet4Address) 0 else 1 }
    .firstOrNull()
    ?.hostAddress
    ?.substringBefore('%')
