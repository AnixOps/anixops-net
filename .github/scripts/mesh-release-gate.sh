#!/usr/bin/env bash
# 组网 release gates (docs/architecture/mesh-client.md, 发布闸门). Since client 1.2.0 the 1.1 gate (kernel 0.3) and the
# 1.2 gate (kernel 0.4) are open in every build, release builds included: client-core's `mesh::ENABLED` and
# `mesh::V04_ENABLED` and the Apple `MeshSupport.enabled` and `MeshSupport.v04Enabled` are constants, no longer opened
# by a build variable or compilation condition. Whether the entry shows is the engine's `capabilities.mesh`. The 1.3 parts
# (custom path editing, the policy switch; kernel 0.5) are NOT compile-gated: 1.3 phones keep custom path editing, and
# the controls that run `mesh_*` edit commands are shown at runtime only when the engine lists the command in
# `capabilities.mesh_commands` (view.mesh_region `canEditPaths`, `canSetPolicy`, ...). No `MESH05_PREVIEW` switch may be added.
# This fails when
#   - a gate constant is not open, or is made to depend on a build variable or compilation condition again;
#   - anything a release build reads sets one of the old preview switches (`ANIXOPS_MESH_PREVIEW`,
#     `ANIXOPS_MESH04_PREVIEW`, `MESH_PREVIEW`, `MESH04_PREVIEW`) or the retired 1.3 one (`MESH05_PREVIEW`), or one is set in the
#     environment that runs this;
#   - an engine start path loses its gate call, or `allow_mesh` is written as a literal `true` (below).
# Usage: mesh-release-gate.sh [--self-test]   (from the repository root)
set -euo pipefail

# The names are split so that this file does not match its own search.
flags=("MESH_""PREVIEW" "MESH04_""PREVIEW" "MESH05_""PREVIEW")
if [ -n "${ANIXOPS_MESH_PREVIEW:-}" ] || [ -n "${ANIXOPS_MESH04_PREVIEW:-}" ] || [ -n "${ANIXOPS_MESH05_PREVIEW:-}" ]; then
    echo "::error::ANIXOPS_${flags[0]}, ANIXOPS_${flags[1]} or ANIXOPS_${flags[2]} is set in the release environment; the 1.1/1.2 gates no longer have a switch and 1.3 has no compile gate (it is gated at runtime by capabilities.mesh_commands)."
    exit 1
fi

# No source writes the engine's gate open by itself: `allow_mesh` is only ever the release gate's value. Tests may spell
# it (Rust: every `#[cfg(test)]` item is skipped through its closing brace, see `lex`; Swift, Kotlin and TypeScript:
# the folders named test, tests, Tests and androidTest). A line of code (comments stripped) that names the field or one
# of its helpers (`allow_mesh`, `allowMesh`, `AllowMesh`) and the word `true` is refused, which covers `allow_mesh: true`,
# `allowMesh = true`, `withAllowMesh(true)`, `withAllowMesh(dict, open: true)`, `set_allow_mesh(x, true)`,
# `allow_mesh_text(x, true)`, `Value::Bool(true)` on the insert line, `["allow_mesh"] = true` and an escaped
# `\"allow_mesh\":true`. The helpers that take a value are also refused when called with it spelled `true` on a line of
# their own (`prepared_start`, `start_gated`, `through_proxy_gated`, `runs_mesh`, `accepts_auto_address`, `joined_into`). That only sees the literal
# written on one line; a value passed in a variable, `!false`, a constant, a macro, a multi-line `insert` or a renamed
# serde field gets past it. So the writers are also counted below: a new call to one of them in non-test code, which is
# how a new start path would get the gate open, changes a count and fails until this script is updated with it.
forbidden='[aA]llow_?[mM]esh.*(^|[^[:alnum:]_])true([^[:alnum:]_]|$)'
helpers='(prepared_start|start_gated|through_proxy_gated|runs_mesh|accepts_auto_address|joined_into|settingAllowMesh|available)\(([^)]*[^[:alnum:]_])?true([^[:alnum:]_]|$)'
# The writers and how many calls of each the non-test code has, in every file together (a call is the name followed by
# `(`, its own `fn`/`func` line not counted): exactly, not at least.
# `accepts_auto_address` is a parse-only probe like `runs_mesh`: its one call is `auto_address_accepted`, with ENABLED.
writers=(
    "allow_mesh_text|3"
    "set_allow_mesh|5"
    "prepared_start|2"
    "start_envelope|1"
    "start_gated|1"
    "through_proxy_gated|1"
    "joined_into|1"
    "runs_mesh|1"
    "accepts_auto_address|1"
    "check_envelope|6"
    "with_allow_mesh|0"
    "with_allow_mesh_text|1"
    "withAllowMesh|2"
    "settingAllowMesh|2"
)

# Source as code, one lexer for every scan below: comments are removed (whole-line `//`, `///`, `//!`, `/* */` blocks and
# spans, a trailing `//`), and a `//` or `/*` inside a "..." string literal (`"http://x"`) stays: strings are read
# (escapes included, one line at a time), as are the char literals `'"'`, `'{'`, `'\"'`; in TypeScript a '...' string too.
# A line that held only a comment is dropped. In the writer scan a Rust file is read without its test code: a
# `#[cfg(test)]` item (a `mod`, a `use`, an `fn`, an `impl`) is skipped through its own closing brace (or its `;`),
# braces counted outside strings and comments, and the production code after it is read again; a `#![cfg(test)]` file
# is skipped whole.
lex() {
    local mode="$1"
    shift
    if [ "$#" -eq 0 ]; then
        echo "::error::no sources for mesh gate"
        return 1
    fi
    # Pass the expression verbatim: awk -v would interpret the escape before the literal opening parenthesis.
    MESH_LITERAL_RULE="${forbidden}|${helpers}" awk -v mode="${mode}" -v writers="${writers[*]}" '
        BEGIN {
            literal = ENVIRON["MESH_LITERAL_RULE"]
            count = split(writers, rules, " ")
            for (w = 1; w <= count; w++) {
                split(rules[w], parts, /[|]/)
                names[w] = parts[1]
                expected[w] = parts[2]
                call[w] = "(^|[^[:alnum:]_])" names[w] "[[:space:]]*[(]"
                declaration[w] = "(fn|func)[[:space:]]+" names[w] "([^[:alnum:]_]|$)"
            }
        }
        # Like grep -c, each writer counts at most once per line, excluding its own declaration.
        function production(text,   w) {
            if (index(text, "true") && text ~ literal) {
                print "::error file=" FILENAME ",line=" FNR "::hard-coded allow_mesh true; use the release gate value."
                bad = 1
            }
            # Every call needs both a literal writer name and an opening parenthesis.
            # Avoid recompiling a different dynamic regex for every writer on every line.
            if (!index(text, "(")) return
            for (w = 1; w <= count; w++) {
                if (index(text, names[w]) && text ~ call[w] && text !~ declaration[w]) calls[w]++
            }
        }
        FNR == 1 {
            block = skipall = skipping = pending = depth = opened = semi = 0
            single = FILENAME ~ /[.]ts$/
        }
        # Starts or goes on skipping an item: bracket depth over the string-free shape of the line.
        function skip_item(shape,   k, ch) {
            for (k = 1; k <= length(shape); k++) {
                ch = substr(shape, k, 1)
                if (ch == "{" || ch == "(" || ch == "[") { depth++; if (ch == "{") opened = 1 }
                else if (ch == "}" || ch == ")" || ch == "]") depth--
                else if (ch == ";" && depth == 0) semi = 1
            }
            skipping = !(depth <= 0 && (opened || semi))
        }
        {
            line = $0; out = ""; shape = ""; hadc = (block ? 1 : 0); n = length(line); i = 1; instr = 0
            # Outside a block comment, a line without quotes or a slash is already code.
            # Keep its full shape for Rust test boundaries and run all checks below.
            if (!block && !index(line, "/") && !index(line, "\"") && !index(line, "\047")) {
                out = shape = line
                i = n + 1
            }
            while (i <= n) {
                c = substr(line, i, 1); two = substr(line, i, 2)
                if (block) {
                    if (two == "*/") { block = 0; i += 2 } else { i++ }
                    continue
                }
                if (instr) {
                    out = out c
                    if (c == "\\") { out = out substr(line, i + 1, 1); i += 2; continue }
                    if (c == quote) { instr = 0; shape = shape c }
                    i++; continue
                }
                if (two == "//") { hadc = 1; break }
                if (two == "/*") { hadc = 1; block = 1; i += 2; continue }
                if (c == "\"" || (single && c == "\047")) { instr = 1; quote = c; out = out c; shape = shape c; i++; continue }
                if (c == "\047" && substr(line, i + 2, 1) == "\047") { out = out substr(line, i, 3); i += 3; continue }
                if (c == "\047" && substr(line, i + 1, 1) == "\\" && substr(line, i + 3, 1) == "\047") { out = out substr(line, i, 4); i += 4; continue }
                out = out c; shape = shape c; i++
            }
            if (hadc && out ~ /^[[:space:]]*$/) { next }
            if (mode == "code") { print out; next }
            # Check preview switches even in Rust test items. C# participates only in this check.
            if (out ~ /ANIXOPS_MESH[0-9]*_PREVIEW|(^|[^[:alnum:]_])MESH[0-9]*_PREVIEW|[Mm]esh0?5(Enabled|_ENABLED)|V05_ENABLED|v05Enabled/) {
                print "::error file=" FILENAME ",line=" FNR "::source reads a 组网 preview switch or a 1.3 gate."
                bad = 1
            }
            if (FILENAME ~ /[.]cs$/) next
            if (FILENAME !~ /[.]rs$/) { production(out); next }
            if (skipall) { next }
            if (skipping) { skip_item(shape); next }
            if (out ~ /^[[:space:]]*#!\[cfg\(test\)\]/) { skipall = 1; next }
            if (out ~ /^[[:space:]]*#\[cfg\(test\)\]/) {
                sub(/^[[:space:]]*#\[cfg\(test\)\]/, "", out); sub(/^[[:space:]]*#\[cfg\(test\)\]/, "", shape)
                pending = 1
                if (out ~ /^[[:space:]]*$/) { next }
            }
            if (pending) {
                if (out ~ /^[[:space:]]*$/ || out ~ /^[[:space:]]*#\[/) { next }
                pending = 0; depth = 0; opened = 0; semi = 0
                skip_item(shape)
                next
            }
            production(out)
        }
        END {
            if (mode == "scan") {
                for (w = 1; w <= count; w++) {
                    if ((calls[w] + 0) != expected[w]) {
                        print "::error::" names[w] "( call count in non-test code is " (calls[w] + 0) ", expected exactly " expected[w] ". Review the start paths and writer list in mesh-release-gate.sh."
                        bad = 1
                    }
                }
                if (bad) exit 1
            }
        }
    ' "$@"
}

# Exercise the same awk on Linux and macOS. A file must not inherit a comment, a Rust test item
# or the TypeScript string mode from its predecessor. Failed probes must fail for the expected reason.
if [[ "${1:-}" == --self-test ]]; then
    tmp="$(mktemp -d)"
    trap 'rm -rf "${tmp}"' EXIT
    writers=("set_allow_mesh|1" "runs_mesh|0")
    printf '%s\n' '#![cfg(test)]' 'runs_mesh(true);' '/*' > "${tmp}/file.rs"
    printf '%s\n' 'fn set_allow_mesh() {}' 'set_allow_mesh(x, open); set_allow_mesh(y, open);' \
        '#[cfg(test)]' 'fn t() { runs_mesh(true); }' > "${tmp}/next.rs"
    printf '%s\n' "let s = '//'; // runs_mesh(true)" > "${tmp}/app.ts"
    printf '%s\n' 'allowMesh = true;' > "${tmp}/app.cs"
    lex scan "${tmp}/file.rs" "${tmp}/next.rs" "${tmp}/app.ts" "${tmp}/app.cs"

    writers=("runs_mesh|0")
    reject() {
        local reason="$1" output
        shift
        if output="$(lex scan "$@" 2>&1)" || [[ "${output}" != *"${reason}"* ]]; then
            echo "::error::expected ${reason}, got ${output}"
            exit 1
        fi
    }
    reject 'no sources'
    printf '%s\n' '#[cfg(test)]' 'fn t() { runs_mesh(true); }' 'runs_mesh(open);' > "${tmp}/writer.rs"
    reject 'count in non-test code is 1' "${tmp}/writer.rs"
    printf '%s\n' "let s = '//'; runs_mesh(open);" > "${tmp}/writer.ts"
    reject 'count in non-test code is 1' "${tmp}/writer.ts"
    printf '%s\n' 'allowMesh = true;' > "${tmp}/app.swift"
    reject 'hard-coded' "${tmp}/file.rs" "${tmp}/app.swift"
    printf '%s\n' 'runs_/**/mesh (open);' > "${tmp}/joined.rs"
    reject 'count in non-test code is 1' "${tmp}/joined.rs"
    printf '%s\n' 'start_gated(x, true);' > "${tmp}/app.kt"
    reject 'hard-coded' "${tmp}/app.kt"
    printf '%s\n' '#![cfg(test)]' 'v05Enabled' > "${tmp}/test.rs"
    reject 'preview switch' "${tmp}/test.rs"
    printf '%s\n' 'v05Enabled' > "${tmp}/app.cs"
    reject 'preview switch' "${tmp}/app.cs"
    exit 0
fi

# Everything that configures a release build: the workflows other than ci.yml, the composite actions, the scripts
# the workflows run, cargo's configuration and every build script, the Apple project
# and package, and the Android build scripts.
# Read without `mapfile` and associative arrays, which the macOS runners' bash 3.2 lacks.
files=()
while IFS= read -r file; do
    files+=("${file}")
done < <(
    {
        find .github/workflows -name '*.yml' ! -name ci.yml
        find .github/actions -type f
        find .github/scripts -type f ! -name mesh-release-gate.sh
        find .cargo -type f
        find . -name build.rs -not -path './target/*' -not -path '*/node_modules/*' -not -path './.git/*'
        echo apps/ios/project.yml
        echo apps/ios/Package.swift
        find apps/android-native -name '*.gradle.kts' -not -path '*/build/*'
        find apps/android-native -name 'gradle.properties' -not -path '*/build/*'
    } 2> /dev/null | sort -u
)
found=0
for file in "${files[@]}"; do
    [ -f "${file}" ] || continue
    # Comments (`#`, `//`) may name the gate; settings may not. Search all three literals at once.
    if grep -nF -e "${flags[0]}" -e "${flags[1]}" -e "${flags[2]}" "${file}" | grep -Ev '^[0-9]+:[[:space:]]*(#|//)'; then
        echo "::error file=${file}::${file} opens the 组网 release gate; only ci.yml test steps may."
        found=1
    fi
done

# `lex` without test skipping; with a function name, only that function's body: from its `fn`/`func` line to the next
# declaration at the same or a shallower indent.
code_of() {
    local file="$1" function="${2:-}"
    if [ -z "${function}" ]; then
        lex code "${file}"
        return
    fi
    lex code "${file}" | awk -v name="${function}" '
        {
            line = $0
            if (!inside && match(line, "(fn|func) " name "[(<]")) {
                inside = 1
                match(line, /^[[:space:]]*/)
                indent = RLENGTH
                print line
                next
            }
            if (inside) {
                match(line, /^[[:space:]]*/)
                if (RLENGTH <= indent && line ~ /(^|[[:space:]])(fn|func) /) {
                    inside = 0
                    next
                }
                print line
            }
        }
    '
}

# The gates themselves: open as constants (1.1 and 1.2), never switched by the environment, no 1.3 switch in source.
# pattern|file|what: the whole line (`grep -x`), leading space allowed; `.` and `;` in the patterns are literal enough.
required=(
    "pub const ENABLED: bool = true;|crates/client-core/src/backend/mesh.rs|mesh::ENABLED (1.1)"
    "pub const V04_ENABLED: bool = ENABLED;|crates/client-core/src/backend/mesh.rs|mesh::V04_ENABLED (1.2)"
    "public static let enabled = true|apps/ios/Sources/NetworkCoreBridge/MeshTunnel.swift|MeshSupport.enabled (1.1)"
    "public static let v04Enabled = enabled|apps/ios/Sources/NetworkCoreBridge/MeshTunnel.swift|MeshSupport.v04Enabled (1.2)"
)
for entry in "${required[@]}"; do
    IFS='|' read -r pattern file what <<< "${entry}"
    # The declaration must be a whole line of its own, so a comment that quotes it does not count.
    if [ ! -f "${file}" ] || ! grep -qxE "[[:space:]]*${pattern}" "${file}"; then
        echo "::error file=${file}::${what} must be open in every build: ${file} lacks '${pattern}'."
        found=1
    fi
done

# The gate that refuses a profile with a mesh outbound while it is closed must still be called by every start path:
# a deleted call leaves the flags closed and the engine (mesh compiled in) starting it. And every envelope handed to an
# engine must carry the engine's own gate, `allow_mesh` set to the release gate (the helper never takes a value): the
# kernel's default is closed, so a deleted call fails closed, but mesh would then never run in a preview build.
# file|function (empty: whole file)|pattern|calls at least. Comments do not count. The two helpers that take the gate as a value
# (Rust `set_allow_mesh`, Swift `settingAllowMesh`) are called only with the release gate (`ENABLED`, `MeshSupport.enabled`)
# and are never public: the checks above pin each call site and each default.
checks=(
    "crates/client-core/src/backend/engine.rs|start|self.start_gated(envelope, node_id, port, super::mesh::ENABLED)|1"
    "crates/client-core/src/backend/engine.rs|start|super::mesh::start_envelope(envelope)|1"
    "crates/client-core/src/backend/engine.rs|start_gated|super::mesh::prepared_start(envelope, open)|1"
    "crates/client-core/src/backend/engine.rs|through_temporary_proxy|through_proxy_gated(envelope, super::mesh::ENABLED, probe)|1"
    "crates/client-core/src/backend/engine.rs|through_proxy_gated|super::mesh::allow_mesh_text(envelope, open)|1"
    "crates/client-core/src/backend/mesh.rs|with_joined|joined_into(dir, envelope, ENABLED)|1"
    "crates/client-core/src/backend/mesh.rs|save_network|save_network_gated(dir, config, ENABLED, request)|1"
    "crates/client-core/src/backend/mesh.rs|set_joined|set_joined_gated(dir, name, joined, ENABLED, request)|1"
    "crates/client-core/src/backend/mesh.rs|save_network_gated|gate_for(open)?|1"
    "crates/client-core/src/backend/mesh.rs|set_joined_gated|gate_for(open)?|1"
    "crates/client-core/src/backend/mesh.rs|joined_into|set_allow_mesh(&mut meshed, open)|1"
    "crates/client-core/src/backend/mesh.rs|with_allow_mesh|set_allow_mesh(config, ENABLED)|1"
    "crates/client-core/src/backend/mesh.rs|with_allow_mesh_text|allow_mesh_text(envelope, ENABLED)|1"
    "crates/client-core/src/backend/mesh.rs|start_envelope|prepared_start(envelope, ENABLED)|1"
    "crates/client-core/src/backend/mesh.rs|prepared_start|allow_mesh_text(envelope, open)|1"
    "crates/client-core/src/backend/mesh/status.rs|engine_runs_mesh|runs_mesh(ENABLED)|1"
    "crates/client-core/src/backend/mesh/status.rs|runs_mesh|set_allow_mesh(&mut profile, open)|1"
    "crates/client-core/src/backend/mesh/status.rs|auto_address_accepted|accepts_auto_address(ENABLED)|1"
    "crates/client-core/src/backend/mesh/status.rs|accepts_auto_address|set_allow_mesh(&mut profile, open)|1"
    "crates/client-core/src/backend/mesh/edit.rs|save|gate_for(ENABLED)?|1"
    "crates/client-core/src/backend/mesh/edit.rs|save|check_envelope(&profile.to_string(),|1"
    "crates/client-core/src/backend/mod.rs|save_my_rules|mesh::check_envelope(|1"
    "crates/client-core/src/backend/impl_routing.rs|save_custom_dns|mesh::check_envelope(|1"
    "crates/client-core/src/backend/impl_routing.rs|replace_data_sources|mesh::check_envelope(|1"
    "crates/client-core/src/backend/impl_routing.rs|replace_devices|mesh::check_envelope(|1"
    "crates/client-core/src/backend/impl_routing.rs|replace_redirects|mesh::check_envelope(|1"
    "crates/client-core/src/backend/mesh.rs|check_envelope|with_allow_mesh_text(envelope)|1"
    "apps/ios/Sources/NetworkCorePacketTunnel/PacketTunnelProvider.swift|beginTunnel|EmbeddedRuntimeConfig.meshGateFailure(of: |1"
    "apps/ios/Sources/NetworkCorePacketTunnel/PacketTunnelProvider.swift|beginMeshOnly|EmbeddedRuntimeConfig.meshGateFailure(of: |1"
    "apps/ios/Sources/NetworkCorePacketTunnel/PacketTunnelProvider.swift|handleAppMessage|EmbeddedRuntimeConfig.meshGateControlRefusal(|1"
    "apps/ios/Sources/NetworkCorePacketTunnel/PacketTunnelProvider.swift|beginMeshOnly|EngineBudget.encoded(|1"
    "apps/ios/Sources/NetworkCorePacketTunnel/PacketTunnelProvider.swift|makeRuntimeSession|EngineBudget.encoded(|3"
    "apps/ios/Sources/NetworkCoreBridge/EngineBudget.swift|encoded|config.withAllowMesh().encoded()|1"
    "apps/ios/Sources/NetworkCoreBridge/EmbeddedRuntimeConfig.swift|withAllowMesh|settingAllowMesh(MeshSupport.enabled)|1"
    "apps/ios/Sources/NetworkCoreBridge/EmbeddedRuntimeConfig.swift|withAllowMesh|settingAllowMesh(object, MeshSupport.enabled)|1"
    "apps/ios/Sources/NetworkCoreBridge/MeshTunnel.swift|available|enabled && engineRunsMesh|1"
    "apps/ios/Sources/NetworkCoreBridge/MeshTunnel.swift||available(enabled: enabled)|1"
    "apps/ios/Sources/NetworkCoreAppHost/EngineCapabilities.swift|answer|EmbeddedRuntimeConfig.withAllowMesh(|1"
)
for check in "${checks[@]}"; do
    IFS='|' read -r file function pattern least <<< "${check}"
    calls=$(code_of "${file}" "${function}" | grep -cF -- "${pattern}" || true)
    if [ "${calls}" -lt "${least}" ]; then
        echo "::error file=${file}::${file}${function:+ (${function})} calls '${pattern}' ${calls} times, expected at least ${least}; the 组网 release gate must guard every engine start."
        found=1
    fi
done

# Run the same lexer once for all source files. Fail closed on a failed find or an empty list.
list="$(mktemp)"
trap 'rm -f "${list}"' EXIT
find crates apps -type f \
    \( -name '*.rs' -o -name '*.swift' -o -name '*.kt' -o -name '*.ts' -o -name '*.cs' \) \
    -not -path '*/target/*' -not -path '*/node_modules/*' -print0 > "${list}"
sources=()
while IFS= read -r -d '' file; do
    case "${file}" in
        */Tests/* | */test/* | */tests/* | */androidTest/* | */node_modules/*) continue ;;
    esac
    sources+=("${file}")
done < "${list}"
lex scan "${sources[@]}" || found=1
exit "${found}"
