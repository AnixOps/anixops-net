#ifndef ANIXOPS_VIEW_H
#define ANIXOPS_VIEW_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * The version of this interface. It changes only when a signature or the shape
 * of the envelope below changes.
 */
uint32_t anixops_view_abi_version(void);

/*
 * Answers one shared-layer command. command is a NUL-terminated name that starts
 * with "view." or "scan."; args_json is a NUL-terminated JSON object with the command's
 * arguments (NULL, an empty string or "null" mean "{}").
 *
 * The answer is a NUL-terminated UTF-8 JSON envelope, either {"ok": answer} or
 * {"error": "reason"}. Release it with anixops_view_free. It is never NULL for
 * a call that could allocate. It may be called from any thread at the same time.
 * A "view." command keeps no state and starts no threads. The "scan." commands
 * (the subnet scan, src/scan.rs) keep the running scan and the last status, and
 * "scan.start" starts a thread.
 */
char *anixops_view_invoke(const char *command, const char *args_json);

/* Releases an answer returned by anixops_view_invoke. NULL is accepted. */
void anixops_view_free(char *answer);

/*
 * The network connection decision of mesh_connection.h, exported from the same
 * library so an app links one copy of the shared layer.
 */
uint8_t anixops_mesh_connection(const char *requested, const char *const *joined, size_t count);

#ifdef __cplusplus
}
#endif

#endif
