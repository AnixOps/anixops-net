/*
 * Configuration sync for the Apple apps (crates/client-sync-ffi, docs/architecture/cloud-sync-apple.md).
 *
 * The app pulls requests and replies to them; the library never calls into the app.
 *
 * Strings passed in are NUL-terminated UTF-8. Every returned char * is JSON, either {"ok": answer} or
 * {"error": "reason"}, and must be released with anixops_sync_free. All functions may be called from any thread.
 * anixops_sync_command and anixops_sync_next_request block: keep them off the main thread, and never run a
 * command on the thread that takes requests, which would wait for itself.
 */
#ifndef ANIXOPS_SYNC_H
#define ANIXOPS_SYNC_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define ANIXOPS_SYNC_ABI_VERSION 1u

uint32_t anixops_sync_abi_version(void);

/* config_json: {"dir": "absolute path of the data folder", "fileKey": "32 random bytes in base64"}. The folder
 * is the app's own (not an App Group), and the app excludes it from backups. The key is made once and kept in
 * the keychain; with another key the sync data is taken as lost and the device joins again.
 * ok: {"handle": n}. error: the folder is already open; config_json is missing, not UTF-8 or cannot be read; the
 * data folder is not an absolute path or cannot be used (it is made when absent); the sync thread cannot be
 * started; or "internal error".
 * When sync is off and a stop during sync_enable left the password stored, it is asked to be deleted
 * (secret.delete); a failed reply leaves that for the next open.
 * Nothing is requested before this returns; take requests from then on. */
char *anixops_sync_open(const char *config_json);

/* A sync command of the desktop clients: sync_status, sync_enable, sync_now, sync_answer_deletions,
 * sync_keep_lost, sync_rechoose, sync_change_passphrase, sync_change_account, sync_reset or sync_disable, with its
 * arguments
 * ("{}" for none). ok: the status, as sync_status answers. error: "sync.<code>", "unknown command", or that sync
 * is stopped. */
char *anixops_sync_command(uint64_t handle, const char *name, const char *args_json);

/* The next request, waiting at most timeout_ms. ok: null when none came, else one of
 *   {"id": n, "type": "snapshot"}
 *       reply: {"revision": n,
 *               "switches": {"blockQuic": bool, "autoUpdate": bool, "autoSelectFastest": bool},
 *               "dns": {"preset": "system"|"encrypted"|"custom"|null, "settings": DnsSettings,
 *                       "texts": {"servers": "", "rules": "", "hosts": ""}|null},
 *               "sources": [{"id": "", "url": "", "name": null, "intervalHours": null}],
 *               "pastedSources": [{"id": "", "content": "", "name": null, "replaces": []}],
 *               "rules": {"kinds": ["DOMAIN", ...], "list": [rule]},
 *               "plugins": ["https://..."],
 *               "notLoaded": [], "unsaved": []}
 *       rule: {"id": "", "kind": "", "value": "", "policy": "", "noResolve": bool, "enabled": bool,
 *              "text": null}
 *       revision goes up with every change of the synced configuration while the handle is open. A part that
 *       cannot be read is left out or named in notLoaded ("source", "pasted-source", "rule", "setting",
 *       "plugin"), never sent as empty or as a default. A part whose store was never saved, or is gone, is sent
 *       empty and named in unsaved until it is saved: what was synced of it is then put back by an apply, never
 *       taken for deleted. "setting" there means the DNS store; the switches have the marker below.
 *       A preference store that was reset reads as defaults without an error, which would be synced as the user's
 *       choice. So the app keeps a "configuration initialised" marker in the same store as the switches, and names
 *       "setting" in notLoaded while the marker is missing. It writes the marker with the configuration while sync
 *       is off, and never makes a missing one again while sync_status says enabled.
 *       id: the app's own name for a row. name, intervalHours: only what the user set. texts: as an apply gave
 *       them. DnsSettings: as Swift's DnsSettings encodes it. kinds: the rule types this platform takes. list:
 *       local rules and then rule lists (kind "RULE-SET", value the address), in the order they match.
 *       plugins: the addresses of those imported from one; nothing else of a plugin is synced.
 *       pastedSources: only the groups whose original text was kept. Leave out older ones without it: an empty
 *       content leaves all pasted links unread.
 *       Store every value an apply gives verbatim (rows, names, texts, addresses) and hand it back as stored: a
 *       normalised one reads as not applied, or as the user's change.
 *   {"id": n, "type": "check", "rules": [rule]}
 *       Which of these the app would not store. reply: {"refused": [index, ...]}. Change nothing.
 *   {"id": n, "type": "apply", "revision": n, only the parts to change:
 *        "switches": {only those to change},
 *        "dns": {"preset"?, "settings"?, "texts"?, "encrypted"?},
 *        "sources": {"add": [source], "update": [source], "remove": [id]},
 *        "pastedSources": {"add": [pasted], "update": [pasted], "remove": [id]},
 *        "rules": [rule], "plugins": {"add": [url], "remove": [url]}}
 *       Change nothing and reply an error when revision is not the current one. reply: anything.
 *       Each part is stored whole or left as it was; what was stored is told by the next snapshot. "dns" is one
 *       part: when its settings cannot be stored, neither is its preset.
 *       Refuse it so when the app's own check rejects a DNS server URL or any other value in it.
 *       dns: store preset, settings and texts as given, keeping Fake-IP as it is; "encrypted" is the
 *       configuration the preset "encrypted" stands for. A new pasted source's takesOver names rows removed by
 *       the same apply: one of them in use passes that on. "rules" is the whole new list, in order; keep each
 *       row's text, and the local data of the rows that carry an id. A plugin to add is stored switched off with
 *       no content and nothing is downloaded: the user imports and reviews it before it can be switched on.
 *   {"id": n, "type": "secret.load", "name": "..."}      reply: the value, or null only when there is none
 *   {"id": n, "type": "secret.store", "name": "...", "value": "..."}   reply: anything
 *   {"id": n, "type": "secret.delete", "name": "..."}    reply: anything, also when there was none
 * Secrets are kept in the keychain (this app's access group, this device only, after first unlock). A keychain
 * that cannot be used now is an error, not null.
 * error: sync is stopped. */
char *anixops_sync_next_request(uint64_t handle, uint32_t timeout_ms);

/* reply_json: {"ok": answer} or {"error": "any reason"}. error: the request is unknown or finished, or the reply
 * is not one (the request keeps waiting). A request waits until it is replied to or sync is stopped. */
char *anixops_sync_reply(uint64_t handle, uint64_t request, const char *reply_json);

/* The app's synced configuration changed (call it after the revision went up). A round follows when it has been
 * quiet for a while. Call it also when a part that was named in notLoaded can be read again. */
char *anixops_sync_local_changed(uint64_t handle);

/* Ends every request that waits for the app as failed, and releases anixops_sync_next_request and whatever waits
 * for such a reply; the handle is then invalid, and nothing more is written to the data folder. Call it when the
 * app leaves the foreground or its background time ends. A network request under way is neither cut off nor
 * waited for: the command that made it returns when it ends, and an upload may still reach the server. */
char *anixops_sync_stop(uint64_t handle);

void anixops_sync_free(char *text);

#ifdef __cplusplus
}
#endif

#endif
