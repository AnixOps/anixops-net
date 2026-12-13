#!/usr/bin/env python3
"""Builds THIRD_PARTY_NOTICES.txt for one release artifact from the package managers' own metadata.

Inputs (each optional, as the artifact needs):
  --cargo LABEL=PATH     `cargo about generate --format json` output for one Cargo workspace (the client's
                         Cargo.lock, or the kernel's for the binaries built from it). Every crate's license text
                         comes from the crate itself (cargo-about), grouped by text. AnixOps's own crates are left out.
  --gradle-deps PATH     `gradle :app:dependencies --configuration releaseRuntimeClasspath` of the Android app;
                         each module's license comes from its POM (following parent POMs) in --gradle-cache, or from
                         the Maven repository when the cache has no POM. Only Apache-2.0 modules are accepted (its
                         text is --apache-text); any other or missing license fails, to be reviewed by hand.
  --pom-cache DIR        a persistent directory of fetched POMs (group/artifact/version/artifact-version.pom): read
                         before any download, and every POM fetched is stored there (release POMs are immutable), so
                         repeated runs do not hit the Maven repositories' rate limits. DIR/.grown marks new entries.
  --extra PATH           a hand-kept notice (third_party/notices/*.txt) for code that no package metadata
                         describes: C libraries compiled in by -sys crates, DLLs shipped beside the client, fonts.
  --require NAME         a package that must appear (guards against a generator silently producing an empty list).

The output starts with the source offer: where AnixOps Net's own source is, and for every MPL-2.0 component
(MPL-2.0 §3.2) where its source code can be obtained.

Usage:
  third_party_notices.py build --title TITLE --out FILE [inputs...]
  third_party_notices.py --self-test
"""

import email.utils
import glob
import json
import os
import random
import re
import socket
import sys
import tempfile
import time
import urllib.error
import urllib.request
import xml.etree.ElementTree as ElementTree

PROJECT_SOURCE = "https://github.com/AnixOps/anixops-net"
OWN_REPOSITORIES = ("https://github.com/AnixOps/",)
APACHE_NAMES = re.compile(r"apache.*(2\.0|version 2)|^apache-2\.0$|apache license, version 2\.0", re.I)
APACHE_URLS = ("apache.org/licenses/license-2.0",)
MAVEN_REPOSITORIES = ("https://dl.google.com/dl/android/maven2", "https://repo.maven.apache.org/maven2")
GOOGLE_GROUPS = ("androidx.", "com.android.", "com.google.android.")
FETCH_ATTEMPTS = 4  # per repository, for transient failures only
FETCH_BACKOFF_SECONDS = 2.0  # doubled after each failed attempt: 2s, 4s, 8s, each stretched by up to JITTER_FRACTION
FETCH_JITTER_FRACTION = 0.5  # concurrent jobs behind one IP must not retry in lockstep
RETRY_AFTER_MAX_SECONDS = 120.0  # a server asking for longer than this is not worth waiting for inside one job
FETCH_TIMEOUT_SECONDS = 30
TRANSIENT_HTTP_STATUS = frozenset({408, 425, 429})  # and every 5xx


class NoticeError(Exception):
    pass


class PomFetchError(NoticeError):
    """The POM could not be fetched for a reason other than not existing: the answer is unknown, not "missing"."""


# --- Cargo ---------------------------------------------------------------------------------------------------------

def is_own_crate(package):
    """AnixOps's own crates: path or git crates of an AnixOps repository under its Apache-2.0 license."""
    repository = (package.get("repository") or "").rstrip("/")
    own_repository = any(repository.startswith(prefix) for prefix in OWN_REPOSITORIES)
    from_registry = (package.get("source") or "").startswith("registry+")
    return own_repository and not from_registry and (package.get("license") or "Apache-2.0") == "Apache-2.0"


def crate_source_url(package):
    source = package.get("source") or ""
    if source.startswith("registry+https://github.com/rust-lang/crates.io-index") or source == "sparse+https://index.crates.io/":
        return f"https://crates.io/api/v1/crates/{package['name']}/{package['version']}/download"
    return package.get("repository") or ""


def read_cargo(label, path):
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    errors = []
    components = []
    for entry in data.get("crates", []):
        package = entry["package"]
        if is_own_crate(package):
            continue
        license_info = str(entry.get("license", ""))
        if license_info in ("Unknown", ""):
            errors.append(f"{label}: no license could be determined for crate {package['name']} {package['version']}")
            continue
        if license_info == "Ignore":
            continue
        components.append({
            "ecosystem": f"Rust crate ({label})",
            "name": package["name"],
            "version": package["version"],
            "license": package.get("license") or license_info,
            "source": crate_source_url(package),
        })
    texts = []
    mpl = []
    for license in data.get("licenses", []):
        users = [u["crate"] for u in license.get("used_by", []) if not is_own_crate(u["crate"])]
        if not users:
            continue
        texts.append({
            "title": f"{license.get('name') or license['id']} ({license['id']})",
            "users": sorted({f"{u['name']} {u['version']}" for u in users}),
            "text": license.get("text", ""),
        })
        if license["id"] == "MPL-2.0":
            for user in users:
                mpl.append({"name": user["name"], "version": user["version"], "source": crate_source_url(user),
                            "repository": user.get("repository") or ""})
    return components, texts, mpl, errors


# --- Gradle --------------------------------------------------------------------------------------------------------

DEPENDENCY_LINE = re.compile(
    r"^[|+\\ -]*--- (?P<group>[\w.\-]+):(?P<name>[\w.\-]+)(?::(?P<version>[\w.\-+]+))?"
    r"(?: -> (?P<resolved>[\w.\-+]+))?(?P<rest>.*)$"
)


def gradle_modules(text):
    """{(group, name, version)} of a `gradle dependencies` tree, without constraints and unresolved entries."""
    modules = set()
    for line in text.splitlines():
        match = DEPENDENCY_LINE.match(line)
        if not match:
            continue
        rest = match.group("rest")
        if "(c)" in rest or "(n)" in rest or "FAILED" in rest:
            continue
        version = match.group("resolved") or match.group("version")
        if not version:
            continue
        modules.add((match.group("group"), match.group("name"), version))
    return modules


def strip_namespaces(element):
    for node in element.iter():
        if isinstance(node.tag, str) and "}" in node.tag:
            node.tag = node.tag.split("}", 1)[1]
    return element


def open_url(url, timeout):
    with urllib.request.urlopen(url, timeout=timeout) as response:
        return response.read().decode("utf-8", errors="replace")


def is_transient(error):
    """Timeouts, connection errors, HTTP 408/425/429 and 5xx may succeed on a retry; other HTTP errors will not."""
    if isinstance(error, urllib.error.HTTPError):
        return error.code in TRANSIENT_HTTP_STATUS or error.code >= 500
    return isinstance(error, (urllib.error.URLError, socket.timeout, TimeoutError, ConnectionError, OSError, EOFError)) \
        or error.__class__.__module__.startswith("http.client")


def retry_after_seconds(error):
    """The server's Retry-After (delta-seconds or HTTP date) as a bounded number of seconds, or None."""
    headers = getattr(error, "headers", None)
    value = headers.get("Retry-After") if headers is not None else None
    if not value:
        return None
    value = str(value).strip()
    try:
        seconds = float(value)
    except ValueError:
        try:
            seconds = email.utils.parsedate_to_datetime(value).timestamp() - time.time()
        except (TypeError, ValueError):
            return None
    return min(max(seconds, 0.0), RETRY_AFTER_MAX_SECONDS)


def backoff_delay(attempt, error):
    """Seconds to wait after failed attempt number `attempt`: Retry-After when sent, else exponential with jitter."""
    asked = retry_after_seconds(error)
    exponential = FETCH_BACKOFF_SECONDS * 2 ** (attempt - 1)
    if asked is not None:
        return max(asked, exponential)
    return exponential * (1 + random.uniform(0, FETCH_JITTER_FRACTION))


def fetch_url(url):
    """(text, None) on success, (None, "404") when the repository does not have the file.

    Transient failures are retried with exponential backoff; each failed attempt is printed with its real error.
    Raises PomFetchError when the attempts run out or the error is not worth retrying (403, 401, ...).
    """
    last = None
    for attempt in range(1, FETCH_ATTEMPTS + 1):
        try:
            return open_url(url, FETCH_TIMEOUT_SECONDS), None
        except urllib.error.HTTPError as error:
            if error.code == 404:
                return None, "404"
            last = error
        except Exception as error:  # noqa: BLE001 - classified below, never swallowed
            last = error
        kind = "transient" if is_transient(last) else "permanent"
        print(f"GET {url} failed ({kind}, attempt {attempt}/{FETCH_ATTEMPTS}): {last.__class__.__name__}: {last}",
              file=sys.stderr)
        if kind == "permanent":
            break
        if attempt < FETCH_ATTEMPTS:
            time.sleep(backoff_delay(attempt, last))
    raise PomFetchError(f"GET {url}: {last.__class__.__name__}: {last}")


def pom_cache_path(pom_cache, group, name, version):
    return os.path.join(pom_cache, group, name, version, f"{name}-{version}.pom")


def store_pom(pom_cache, group, name, version, text):
    """Keep a fetched POM for later runs (release POMs are immutable); written atomically, marks the cache as grown."""
    path = pom_cache_path(pom_cache, group, name, version)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    temporary = f"{path}.{os.getpid()}.tmp"
    with open(temporary, "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(temporary, path)
    with open(os.path.join(pom_cache, ".grown"), "w", encoding="utf-8") as f:
        f.write("1\n")


def fetch_pom(group, name, version, cache, pom_cache=None):
    """The POM text from the Gradle cache, the persistent POM cache or a Maven repository; None only when every
    repository answers 404. A POM fetched from a repository is stored in pom_cache (a 404 is never stored).

    A repository that fails (after retries) is not a 404: unless another repository delivers the POM, this raises
    PomFetchError, so a network failure is never reported as a missing POM.
    """
    pattern = os.path.join(cache, group, name, version, "*", f"{name}-{version}.pom")
    for path in sorted(glob.glob(pattern)):
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    if pom_cache:
        try:
            with open(pom_cache_path(pom_cache, group, name, version), encoding="utf-8", errors="replace") as f:
                return f.read()
        except FileNotFoundError:
            pass
    repositories = MAVEN_REPOSITORIES if group.startswith(GOOGLE_GROUPS) else MAVEN_REPOSITORIES[::-1]
    relative = f"{group.replace('.', '/')}/{name}/{version}/{name}-{version}.pom"
    failures = []
    for repository in repositories:
        try:
            text, _ = fetch_url(f"{repository}/{relative}")
        except PomFetchError as error:
            failures.append(str(error))
            continue
        if text is not None:
            if pom_cache:
                store_pom(pom_cache, group, name, version, text)
            return text
    if failures:
        raise PomFetchError("; ".join(failures))
    return None


def pom_licenses(group, name, version, cache, pom_cache=None, depth=0):
    """[(name, url)] from the POM, or from its parents when it declares none."""
    if depth > 8:
        return []
    text = fetch_pom(group, name, version, cache, pom_cache)
    if text is None:
        return None
    root = strip_namespaces(ElementTree.fromstring(text.encode("utf-8")))
    licenses = [((node.findtext("name") or "").strip(), (node.findtext("url") or "").strip())
                for node in root.findall("./licenses/license")]
    if licenses:
        return licenses
    parent = root.find("./parent")
    if parent is None:
        return []
    return pom_licenses(parent.findtext("groupId", "").strip(), parent.findtext("artifactId", "").strip(),
                        parent.findtext("version", "").strip(), cache, pom_cache, depth + 1)


def is_apache(license_name, license_url):
    return bool(APACHE_NAMES.search(license_name)) or any(u in license_url.lower() for u in APACHE_URLS)


def read_gradle(path, cache, apache_text, pom_cache=None):
    with open(path, encoding="utf-8") as f:
        modules = gradle_modules(f.read())
    components, errors, users = [], [], []
    if not modules:
        errors.append(f"{path}: no Gradle modules found")
    for group, name, version in sorted(modules):
        coordinates = f"{group}:{name} {version}"
        try:
            licenses = pom_licenses(group, name, version, cache, pom_cache)
        except PomFetchError as error:
            errors.append(f"Gradle module {coordinates}: NETWORK FAILURE while fetching its POM (the POM was not "
                          f"found missing; retry the job): {error}")
            continue
        if licenses is None:
            errors.append(f"Gradle module {coordinates}: POM not found in the Gradle cache (and every Maven repository answered 404)")
            continue
        if not licenses:
            errors.append(f"Gradle module {coordinates}: its POM declares no license")
            continue
        if not any(is_apache(n, u) for n, u in licenses):
            errors.append(f"Gradle module {coordinates}: license {licenses} is not Apache-2.0; add its notice by hand")
            continue
        components.append({"ecosystem": "Android library (Gradle)", "name": f"{group}:{name}", "version": version,
                           "license": "Apache-2.0", "source": ""})
        users.append(coordinates)
    texts = []
    if users:
        texts.append({"title": "Apache License 2.0 (Apache-2.0)", "users": users, "text": read_text(apache_text)})
    return components, texts, [], errors


# --- output --------------------------------------------------------------------------------------------------------

def read_text(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().replace("\r\n", "\n").strip()


def render(title, components, texts, mpl, extras):
    rule = "=" * 78
    out = [
        f"{title}: third-party software notices",
        rule,
        "",
        "AnixOps Net is open source under the Apache License 2.0. Its complete source code, including the",
        f"build scripts used to make this artifact, is available at {PROJECT_SOURCE}.",
        "",
        "This artifact contains the third-party software listed below, each under its own license. The full",
        "license texts and copyright notices follow the list.",
        "",
        "SOURCE CODE OF MPL-2.0 COMPONENTS",
        "-" * 78,
    ]
    if mpl:
        out += [
            "The following components are distributed under the Mozilla Public License 2.0 and are used",
            "unmodified. As MPL-2.0 section 3.2 requires, their source code is available from these addresses:",
            "",
        ]
        for entry in sorted(mpl, key=lambda e: (e["name"], e["version"])):
            line = f"  - {entry['name']} {entry['version']}: {entry['source']}"
            if entry.get("repository") and entry["repository"] != entry["source"]:
                line += f" (repository: {entry['repository']})"
            out.append(line)
        out += ["", "The MPL-2.0 text is included below. On request, contact@anixops.com also sends these sources."]
    else:
        out.append("None of the components below is under the Mozilla Public License.")
    out += ["", "COMPONENTS", "-" * 78]
    seen = set()
    for component in sorted(components, key=lambda c: (c["ecosystem"], c["name"].lower(), c["version"])):
        key = (component["ecosystem"], component["name"], component["version"])
        if key in seen:
            continue
        seen.add(key)
        out.append(f"  {component['name']} {component['version']} [{component['license']}] ({component['ecosystem']})")
    for extra in extras:
        out.append(f"  {read_text(extra).splitlines()[0]}")
    out += ["", "LICENSE TEXTS AND NOTICES", "-" * 78]
    for extra in extras:
        out += ["", rule, read_text(extra)]
    for text in texts:
        out += ["", rule, text["title"], "Used by: " + ", ".join(text["users"]), "", text["text"].strip()]
    return "\n".join(out).rstrip() + "\n"


def build(args):
    title = out_path = None
    cargo, extras, required = [], [], []
    gradle_deps = gradle_cache = apache_text = pom_cache = None
    rest = list(args)
    while rest:
        option = rest.pop(0)
        if not rest:
            raise NoticeError(f"{option} needs a value")
        value = rest.pop(0)
        if option == "--title":
            title = value
        elif option == "--out":
            out_path = value
        elif option == "--cargo":
            label, _, path = value.partition("=")
            if not path:
                raise NoticeError("--cargo takes LABEL=PATH")
            cargo.append((label, path))
        elif option == "--gradle-deps":
            gradle_deps = value
        elif option == "--gradle-cache":
            gradle_cache = value
        elif option == "--pom-cache":
            pom_cache = value
        elif option == "--apache-text":
            apache_text = value
        elif option == "--extra":
            extras.append(value)
        elif option == "--require":
            required.append(value)
        else:
            raise NoticeError(f"unknown option {option}")
    if not title or not out_path:
        raise NoticeError("--title and --out are required")
    if gradle_deps and not (gradle_cache and apache_text):
        raise NoticeError("--gradle-deps needs --gradle-cache and --apache-text")

    components, texts, mpl, errors = [], [], [], []
    for label, path in cargo:
        parts = read_cargo(label, path)
        components += parts[0]; texts += parts[1]; mpl += parts[2]; errors += parts[3]
    if gradle_deps:
        parts = read_gradle(gradle_deps, gradle_cache, apache_text, pom_cache)
        components += parts[0]; texts += parts[1]; mpl += parts[2]; errors += parts[3]
    for extra in extras:
        if not os.path.isfile(extra) or not read_text(extra):
            errors.append(f"{extra}: missing or empty")
    names = {c["name"] for c in components}
    extra_text = "\n".join(read_text(e) for e in extras if os.path.isfile(e))
    for name in required:
        if name not in names and name not in extra_text:
            errors.append(f"required component {name} is not in the notices")
    if mpl and not any(t["title"].endswith("(MPL-2.0)") for t in texts):
        errors.append("MPL-2.0 components are listed but the MPL-2.0 text is missing")
    if errors:
        raise NoticeError("\n".join(errors))
    text = render(title, components, texts, mpl, extras)
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"{out_path}: {len({(c['ecosystem'], c['name'], c['version']) for c in components})} components, "
          f"{len(mpl)} MPL-2.0, {len(extras)} hand-kept notices")


# --- self-test -----------------------------------------------------------------------------------------------------

def self_test():
    failures = []
    work = tempfile.mkdtemp()

    def write(name, content):
        path = os.path.join(work, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(content if isinstance(content, str) else json.dumps(content))
        return path

    def crate(name, version, license, repository="", source="registry+https://github.com/rust-lang/crates.io-index"):
        return {"name": name, "version": version, "license": license, "repository": repository, "source": source}

    ring = crate("ring", "0.17.14", "Apache-2.0 AND ISC")
    cssparser = crate("cssparser", "0.36.0", "MPL-2.0", "https://github.com/servo/rust-cssparser")
    own = crate("client-core", "0.3.0", "Apache-2.0", "https://github.com/AnixOps/anixops-net", None)
    vendored = crate("netstack-smoltcp", "0.2.4", "MIT OR Apache-2.0", "", None)
    cargo_ok = write("cargo.json", {
        "overview": [],
        "licenses": [
            {"name": "ISC License", "id": "ISC", "text": "ISC text ring", "used_by": [{"crate": ring, "path": None}]},
            {"name": "Mozilla Public License 2.0", "id": "MPL-2.0", "text": "MPL text",
             "used_by": [{"crate": cssparser, "path": None}]},
            {"name": "Apache License 2.0", "id": "Apache-2.0", "text": "Apache text",
             "used_by": [{"crate": own, "path": None}, {"crate": vendored, "path": None}]},
        ],
        "crates": [{"package": ring, "license": "Apache-2.0 AND ISC"},
                   {"package": cssparser, "license": "MPL-2.0"},
                   {"package": own, "license": "Apache-2.0"},
                   {"package": vendored, "license": "MIT OR Apache-2.0"}],
    })
    cargo_unknown = write("cargo-unknown.json", {
        "overview": [], "licenses": [],
        "crates": [{"package": crate("mystery", "1.0.0", None), "license": "Unknown"}],
    })
    apache = write("LICENSE", "Apache License\nVersion 2.0, January 2004")
    cache = os.path.join(work, "gradle")
    write("gradle/androidx.core/core/1.16.0/abc/core-1.16.0.pom",
          '<project xmlns="http://maven.apache.org/POM/4.0.0"><licenses><license>'
          "<name>The Apache Software License, Version 2.0</name>"
          "<url>http://www.apache.org/licenses/LICENSE-2.0.txt</url></license></licenses></project>")
    write("gradle/com.google.guava/listenablefuture/1.0/abc/listenablefuture-1.0.pom",
          "<project><parent><groupId>com.google.guava</groupId><artifactId>guava-parent</artifactId>"
          "<version>26.0-android</version></parent></project>")
    write("gradle/com.google.guava/guava-parent/26.0-android/abc/guava-parent-26.0-android.pom",
          "<project><licenses><license><name>The Apache Software License, Version 2.0</name></license>"
          "</licenses></project>")
    write("gradle/org.example/gpl/1.0/abc/gpl-1.0.pom",
          "<project><licenses><license><name>GNU General Public License</name></license></licenses></project>")
    gradle_ok = write("deps.txt",
                      "releaseRuntimeClasspath - Runtime classpath of /release.\n"
                      "+--- androidx.core:core:1.16.0\n"
                      "|    \\--- com.google.guava:listenablefuture:1.0 (*)\n"
                      "+--- androidx.core:core -> 1.16.0 (c)\n"
                      "\\--- project :core\n")
    gradle_gpl = write("deps-gpl.txt", "+--- org.example:gpl:1.0\n")
    extra = write("third_party/quickjs-ng.txt", "QuickJS-ng (bundled)\nhttps://github.com/quickjs-ng/quickjs\n\nMIT")
    out = os.path.join(work, "NOTICES.txt")

    def run(label, args, want_ok):
        try:
            build(args + ["--title", "AnixOps Net test", "--out", out])
            ok = True
            detail = ""
        except NoticeError as error:
            ok = False
            detail = str(error)
        if ok != want_ok:
            failures.append(f"{label}: expected {'success' if want_ok else 'failure'} {detail}")

    run("cargo, gradle and extra", ["--cargo", f"client={cargo_ok}",
                                         "--gradle-deps", gradle_ok, "--gradle-cache", cache, "--apache-text", apache,
                                         "--extra", extra, "--require", "ring",
                                         "--require", "QuickJS-ng"], True)
    text = read_text(out) if os.path.exists(out) else ""
    for expected in ["cssparser 0.36.0: https://crates.io/api/v1/crates/cssparser/0.36.0/download",
                     "ring 0.17.14 [Apache-2.0 AND ISC]", "netstack-smoltcp 0.2.4",
                     "androidx.core:core 1.16.0 [Apache-2.0]",
                     "com.google.guava:listenablefuture 1.0", "QuickJS-ng (bundled)", "MPL text", PROJECT_SOURCE]:
        if expected not in text:
            failures.append(f"output lacks {expected!r}")
    if "client-core" in text:
        failures.append("output lists AnixOps's own crate")
    # The component list names each module once; the "Used by" line of its license text names it again.
    if text.count("  androidx.core:core 1.16.0 [") != 1:
        failures.append("a Gradle constraint line was listed as a module")
    run("unknown crate license", ["--cargo", f"client={cargo_unknown}"], False)
    run("non-Apache Gradle module", ["--gradle-deps", gradle_gpl, "--gradle-cache", cache, "--apache-text", apache],
        False)
    run("missing required component", ["--cargo", f"client={cargo_ok}", "--require", "rquickjs-sys"], False)
    run("missing extra file", ["--extra", os.path.join(work, "nope.txt")], False)
    if gradle_modules("+--- a:b:1.0 (n)\n+--- c:d -> 2.0\n") != {("c", "d", "2.0")}:
        failures.append("gradle_modules parsing")

    # fetch_pom: 404 from every repository is "missing"; anything else is a failure, never a missing POM.
    pom = "<project><licenses><license><name>Apache-2.0</name></license></licenses></project>"
    saved = (open_url, time.sleep)
    sleeps = []
    calls = []
    time.sleep = sleeps.append

    def http_error(code):
        return urllib.error.HTTPError("https://x", code, "err", {}, None)

    def serve(responses):
        def opener(url, timeout):
            calls.append(url)
            outcome = responses(url, len([c for c in calls if c == url]))
            if isinstance(outcome, BaseException):
                raise outcome
            return outcome
        return opener

    def check_fetch(label, responses, want, group="androidx.core"):
        del calls[:], sleeps[:]
        globals()["open_url"] = serve(responses)
        try:
            got = fetch_pom(group, "core", "1.0", os.path.join(work, "empty-cache"))
        except PomFetchError:
            got = "raises"
        if got != want:
            failures.append(f"fetch_pom {label}: expected {want!r}, got {got!r}")

    try:
        check_fetch("first try", lambda url, n: pom, pom)
        if len(calls) != 1 or not calls[0].startswith("https://dl.google.com/"):
            failures.append(f"fetch_pom: Google group should ask Google Maven first: {calls}")
        check_fetch("transient then success", lambda url, n: pom if n == 3 else urllib.error.URLError("reset"), pom)
        if len(sleeps) != 2 or not all(base <= slept <= base * (1 + FETCH_JITTER_FRACTION)
                                       for slept, base in zip(sleeps, (FETCH_BACKOFF_SECONDS, FETCH_BACKOFF_SECONDS * 2))):
            failures.append(f"fetch_pom: backoff should double with jitter: {sleeps}")
        retry_error = urllib.error.HTTPError("https://x", 429, "err", {"Retry-After": "30"}, None)
        check_fetch("429 with Retry-After then success", lambda url, n: pom if n == 2 else retry_error, pom)
        if sleeps != [30.0]:
            failures.append(f"fetch_pom: Retry-After should be honoured: {sleeps}")
        huge = urllib.error.HTTPError("https://x", 429, "err", {"Retry-After": "86400"}, None)
        if backoff_delay(1, huge) != RETRY_AFTER_MAX_SECONDS or retry_after_seconds(http_error(429)) is not None:
            failures.append("fetch_pom: Retry-After must be bounded and optional")
        junk = urllib.error.HTTPError("https://x", 503, "err", {"Retry-After": "soon"}, None)
        if retry_after_seconds(junk) is not None:
            failures.append("fetch_pom: unparsable Retry-After must be ignored")
        # The persistent POM cache: a miss fetches and stores, a hit never touches the network, a 404 is not stored.
        pom_cache = os.path.join(work, "pom-cache")
        del calls[:]
        globals()["open_url"] = serve(lambda url, n: pom)
        if fetch_pom("org.example", "x", "1.0", os.path.join(work, "empty-cache"), pom_cache) != pom or len(calls) != 1:
            failures.append(f"fetch_pom: cache miss should fetch once: {calls}")
        globals()["open_url"] = serve(lambda url, n: http_error(503))
        del calls[:]
        if fetch_pom("org.example", "x", "1.0", os.path.join(work, "empty-cache"), pom_cache) != pom or calls:
            failures.append(f"fetch_pom: cache hit must not use the network: {calls}")
        if not os.path.exists(os.path.join(pom_cache, ".grown")):
            failures.append("fetch_pom: storing a POM should mark the cache as grown")
        globals()["open_url"] = serve(lambda url, n: http_error(404))
        if fetch_pom("org.example", "gone", "1.0", os.path.join(work, "empty-cache"), pom_cache) is not None \
                or os.path.exists(pom_cache_path(pom_cache, "org.example", "gone", "1.0")):
            failures.append("fetch_pom: a 404 must stay a missing POM and must not be cached")
        check_fetch("429 then success", lambda url, n: pom if n == 2 else http_error(429), pom)
        check_fetch("timeout then success", lambda url, n: pom if n == 2 else socket.timeout("timed out"), pom)
        check_fetch("404 on google, found on central", lambda url, n: http_error(404) if "dl.google" in url else pom, pom)
        check_fetch("404 everywhere is missing", lambda url, n: http_error(404), None)
        if len(calls) != 2 or sleeps:
            failures.append(f"fetch_pom: a 404 must not be retried: {calls} {sleeps}")
        check_fetch("persistent 503 raises", lambda url, n: http_error(503), "raises")
        if len(calls) != 2 * FETCH_ATTEMPTS:
            failures.append(f"fetch_pom: expected {FETCH_ATTEMPTS} attempts per repository, got {len(calls)}")
        check_fetch("persistent timeout raises", lambda url, n: socket.timeout("timed out"), "raises")
        check_fetch("404 on one, 503 on the other raises", lambda url, n: http_error(404) if "dl.google" in url
                    else http_error(503), "raises")
        check_fetch("403 raises without retry", lambda url, n: http_error(403), "raises")
        if len(calls) != 2 or sleeps:
            failures.append(f"fetch_pom: 403 must fail fast: {calls} {sleeps}")
        # The error text keeps the real exception.
        globals()["open_url"] = serve(lambda url, n: urllib.error.URLError("Temporary failure in name resolution"))
        try:
            fetch_pom("org.example", "x", "1.0", cache)
            failures.append("fetch_pom: network failure did not raise")
        except PomFetchError as error:
            if "Temporary failure in name resolution" not in str(error):
                failures.append(f"fetch_pom: real exception lost: {error}")
        # Through the build: a network failure fails the job with a network message, not "POM not found".
        write("deps-net.txt", "+--- org.example:netfail:1.0\n")
        globals()["open_url"] = serve(lambda url, n: urllib.error.URLError("connection reset"))
        _, _, _, errors = read_gradle(os.path.join(work, "deps-net.txt"), os.path.join(work, "empty-cache"), apache)
        if len(errors) != 1 or "NETWORK FAILURE" not in errors[0] or "POM not found" in errors[0]:
            failures.append(f"read_gradle: network failure message wrong: {errors}")
        globals()["open_url"] = serve(lambda url, n: http_error(404))
        _, _, _, errors = read_gradle(os.path.join(work, "deps-net.txt"), os.path.join(work, "empty-cache"), apache)
        if len(errors) != 1 or "POM not found" not in errors[0] or "NETWORK" in errors[0]:
            failures.append(f"read_gradle: missing POM message wrong: {errors}")
    finally:
        globals()["open_url"] = saved[0]
        time.sleep = saved[1]

    for failure in failures:
        print(f"::error::self-test: {failure}")
    if failures:
        return 1
    print("third_party_notices self-test: all cases pass")
    return 0


def main():
    args = sys.argv[1:]
    if args == ["--self-test"]:
        sys.exit(self_test())
    if not args or args[0] != "build":
        sys.exit(__doc__)
    try:
        build(args[1:])
    except NoticeError as error:
        for line in str(error).splitlines():
            print(f"::error::{line}")
        sys.exit(1)


if __name__ == "__main__":
    main()
