/* Test executable only. Each requested Apple slice must link the new symbol;
 * the native macOS slice also exercises it with no packets or settings in flight.
 * No Network Extension or system route changes are involved. */
#include "networkcore_ios_runtime.h"

int main(void) {
    static const uint8_t config[] =
        "{\"schema_version\":1,\"profile_id\":\"abi-probe\",\"outbound\":{\"type\":\"direct\"}}";
    NetworkCoreRuntime *previous = NULL, *next = NULL;
    if (networkcore_ios_abi_version() != 1 || networkcore_ios_schema_version() != 1 ||
        networkcore_ios_feature_set_version() != 8)
        return 1;
    if (networkcore_ios_runtime_init_replacing(config, sizeof(config) - 1, NULL, &next) !=
        NETWORKCORE_IOS_ERR_INVALID_ARGUMENT || next != NULL)
        return 2;
    if (networkcore_ios_runtime_init(config, sizeof(config) - 1, &previous) != NETWORKCORE_IOS_OK ||
        previous == NULL)
        return 3;
    int32_t result = networkcore_ios_runtime_init_replacing(config, sizeof(config) - 1, previous, &next);
    if (result != NETWORKCORE_IOS_OK || next == NULL || next == previous) {
        networkcore_ios_runtime_free_handle(previous);
        return 4;
    }
    networkcore_ios_runtime_free_handle(previous);
    NetworkCoreBuffer status = {0};
    result = networkcore_ios_runtime_collect_status(next, &status);
    int valid = result == NETWORKCORE_IOS_OK && status.ptr != NULL && status.len > 0;
    if (result == NETWORKCORE_IOS_OK)
        networkcore_ios_runtime_free_buffer(status);
    networkcore_ios_runtime_free_handle(next);
    return valid ? 0 : 5;
}
