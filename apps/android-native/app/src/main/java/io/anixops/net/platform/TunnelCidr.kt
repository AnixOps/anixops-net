package io.anixops.net.platform

import java.io.File

/**
 * The CIDR text the Rust client puts in a tunnel request (`addresses`, `routes`): `address/length`, with the host bits
 * of an address set when it is the interface's own (`198.51.100.9/24`). Read here only to hand it to
 * `VpnService.Builder`; what is allowed on the interface is decided by the shared layer (`view.interface_addresses`).
 */
internal object TunnelCidr {
    /** Splits `value` into its address literal and prefix length; throws [IllegalArgumentException] otherwise. */
    fun parse(value: String): Pair<String, Int> {
        val slash = value.lastIndexOf('/')
        require(slash > 0) { "Not a CIDR range: $value" }
        val address = value.substring(0, slash)
        val prefix = value.substring(slash + 1).toIntOrNull()
            ?: throw IllegalArgumentException("Not a CIDR range: $value")
        val v6 = address.contains(':')
        require(if (v6) isV6Literal(address) else isV4Literal(address)) { "Not an address: $address" }
        require(prefix in 0..(if (v6) V6_BITS else V4_BITS)) { "Not a prefix length: $value" }
        return Pair(address, prefix)
    }

    private fun isV4Literal(text: String): Boolean {
        val parts = text.split('.')
        return parts.size == V4_PARTS && parts.all { part ->
            part.isNotEmpty() && part.length <= 3 && part.all { it in '0'..'9' } && part.toInt() <= MAX_OCTET
        }
    }

    /** Only the characters of an address literal, so that a name is never resolved on the way to the builder. */
    private fun isV6Literal(text: String): Boolean =
        text.length >= 2 && text.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' || it == ':' || it == '.' } &&
            text.count { it == ':' } in 2..MAX_COLONS

    private const val V4_BITS = 32
    private const val V6_BITS = 128
    private const val V4_PARTS = 4
    private const val MAX_OCTET = 255
    private const val MAX_COLONS = 7
}

/** Where the engine keeps the address it chose for itself (`mesh_state_dir`); see `docs/architecture/mesh-client.md`. */
internal object MeshStateDir {
    private const val NAME = "mesh-state"

    /**
     * A directory of its own under the app's no-backup storage: a restored phone must not reuse a saved address that a
     * peer holds by now. Not created here; the engine makes it, private to the app (mode 0700), and refuses a wider one.
     */
    fun path(noBackupFilesDir: File): String = File(noBackupFilesDir, NAME).absolutePath
}
