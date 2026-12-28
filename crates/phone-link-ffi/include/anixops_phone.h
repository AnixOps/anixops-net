/*
 * The phone's side of the MCP link for the iOS app (crates/phone-link-ffi, docs/mcp-mobile.md).
 *
 * The app pulls requests and replies to them; the library never calls into the app.
 *
 * Strings passed in are NUL-terminated UTF-8. Every returned char * is JSON, either {"ok": answer} or
 * {"error": "reason"}, and must be released with anixops_phone_free. All functions may be called from any
 * thread. anixops_phone_join, anixops_phone_next_request and anixops_phone_stop block: keep them off the
 * main thread.
 *
 * A computer's id is the base64url SHA-256 of its certificate (43 characters).
 */
#ifndef ANIXOPS_PHONE_H
#define ANIXOPS_PHONE_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define ANIXOPS_PHONE_ABI_VERSION 1u

uint32_t anixops_phone_abi_version(void);

/* ok: {"certificate": "...", "key": "...", "id": "..."}. Keep it where only this app can read it (the
 * keychain); pass the same JSON back as identity_json (id is ignored). */
char *anixops_phone_identity_generate(void);

/* Calls the computer of a scanned pairing code. request_json:
 * {"code": "anxpair1:...", "name": "this phone's name", "port": <where the phone will listen, not 0>,
 *  "addresses": ["further addresses of the phone"] (optional)}
 * ok: {"id": "...", "name": "..."} of the computer. Add the id to the paired list only after the user
 * confirmed that name. For a first pairing, start a server with port 0 to learn a port, and keep that port. */
char *anixops_phone_join(const char *identity_json, const char *request_json);

/* Listens on port (0: any free one) for the computers in paired_json (a JSON list of ids). The content level
 * starts at "summary". ok: {"handle": n, "port": p}. Listen only while the user keeps it on, the app is in
 * the foreground and the client is connected. */
char *anixops_phone_start(const char *identity_json, uint16_t port, const char *paired_json);

/* The next request, waiting at most timeout_ms. ok: null when none came, else
 * {"id": n, "computer": "...", "call": "agent.status", "name": "for the access log", "args": {...},
 *  "expires_in_ms": n}
 * or, for a request the library refused itself (nothing to reply, record it as refused):
 * {"id": n, "computer": "...", "call": "...", "name": "...", "refused": "why"}
 * error: the server is stopped.
 *
 * call, its args and the answer the reply carries (shapes of client-mcp's backend types):
 *   agent.access   {}                      {"read": bool, "act": bool}   (content is added by the library)
 *   agent.status   {}                      Status
 *   agent.nodes    {}                      [NodeGroup]
 *   agent.logs     {"limit": n}            [LogLine], oldest first
 *   agent.engine   {"request": {...}}      the engine's answer to exactly this request; the library strips it
 *   agent.act      {"action": {...}}       {} once done
 *   agent.refused  {"tool": "..."}         {}   (record it if the settings do refuse that tool)
 * The app still has to check the user's switches and that the client is connected. */
char *anixops_phone_next_request(uint64_t handle, uint32_t timeout_ms);

/* Call after the user confirmed an agent.act (or a grant covers it) and immediately before taking it. false:
 * do not take it (answered or timed out, over 60 s since it arrived, computer removed, server stopped, or
 * already begun). After true, reply with the result before stopping the server for that action's sake. */
bool anixops_phone_begin_action(uint64_t handle, uint64_t request);

/* reply_json: {"ok": answer} or {"error": "access_off" | "act_off" | "denied" | "no_answer" |
 * "not_connected" | "any sentence that may be shown"}. error: the request is unknown or finished, the reply is
 * not one (the request keeps waiting), or the answer cannot be passed on (the computer is told it failed). */
char *anixops_phone_reply(uint64_t handle, uint64_t request, const char *reply_json);

/* How much of captured requests computers may see: "summary", "headers" or "bodies". */
char *anixops_phone_set_content(uint64_t handle, const char *level);

/* Replaces the paired computers; the links of those no longer listed are closed. */
char *anixops_phone_set_paired(uint64_t handle, const char *paired_json);

/* Closes the links of one computer and drops its waiting requests; it may connect again while paired. */
char *anixops_phone_disconnect(uint64_t handle, const char *computer);

/* Releases every waiting call and closes the port and every link; the handle is then invalid. Within half a
 * second of the reply to an action it first waits, so that the answer is sent. */
char *anixops_phone_stop(uint64_t handle);

void anixops_phone_free(char *text);

#ifdef __cplusplus
}
#endif

#endif
