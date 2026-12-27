package io.anixops.net.platform

import java.net.InetAddress
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which default-route gateway is the router. */
class RouterTest {
    private fun address(text: String) = InetAddress.getByName(text)

    @Test
    fun theIpv4GatewayComesFirst() {
        assertEquals("192.168.1.1", routerAddress(listOf(address("2001:db8::1"), address("192.168.1.1"))))
    }

    @Test
    fun linkLocalIpv6AndRoutesWithoutAGatewayAreSkipped() {
        assertNull(routerAddress(listOf(address("fe80::1"), address("::"), address("0.0.0.0"), null)))
        assertEquals("2001:db8:0:0:0:0:0:1", routerAddress(listOf(address("fe80::1"), address("2001:db8::1"))))
    }
}
