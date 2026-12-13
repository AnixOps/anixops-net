#ifndef ANIXOPS_MESH_CONNECTION_H
#define ANIXOPS_MESH_CONNECTION_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Pass NULL for an automatic request or a NUL-terminated network name for a
 * named request. Supply count pointers to NUL-terminated names in joined.
 * Joined names match byte for byte. Null and empty entries are ignored.
 * Returns 0 for denied, 1 for automatic, or 2 for a matching named request.
 */
uint8_t anixops_mesh_connection(const char *requested, const char *const *joined, size_t count);

#ifdef __cplusplus
}
#endif

#endif
