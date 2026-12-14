"""Require every selected CI job, keeping optional Apple previews off the PR critical path."""

import json
import os
import sys

COMPILE = {"swift", "apple-ios-runtime", "ios-xcode-build", "apple-release-compile"}
POST = {
    "apple-mac-ui-tests", "apple-mac-sidebar", "apple-mac-screenshots", "apple-ios-screenshots-shoot",
    "apple-ios-screenshots", "apple-ios-tests", "apple-ios-parity", "apple-mac-parity",
}
PLATFORMS = {
    "rust": {"rust-linux", "rust-deps"},
    "windows": {"windows"},
    "windows_native": {"windows-native"},
    "linux_native": {"linux-native"},
    "android_native": {"android-native", "android-native-smoke"},
    "apple": COMPILE,
}


def evaluate(layer, event, flags, results):
    errors, notes = [], []
    required = {"changes"}
    preview = layer == "post" and event == "pull_request"
    if layer == "build":
        required.update({"ui-rules", "parity-static"})
        for flag, jobs in PLATFORMS.items():
            if flags.get(flag) == "true":
                required.update(jobs)
        if any(flags.get(key) == "true" for key in ("rust", "apple", "apple_deferred", "android_native")):
            required.add("third-party-notices")
        if flags.get("apple_deferred") == "true":
            if event != "pull_request" or flags.get("apple") != "false":
                errors.append("Invalid Apple deferral")
            notes.append("Apple compilation and unit tests deferred to the merge queue.")
        if event == "pull_request":
            if flags.get("apple_post") == "true":
                notes.append("Apple UI, screenshot and parity results appear separately in Apple preview report.")
            else:
                notes.append("Apple UI, screenshot and parity checks run after the merge.")
    elif layer == "post":
        required.add("build-summary")
        if preview:
            for job in sorted(POST):
                if results.get(job) != "success":
                    notes.append(f"{job} = {results.get(job, 'missing')} (optional PR preview)")
        elif flags.get("apple_post") == "true":
            required.update(POST)
        elif event == "merge_group":
            notes.append("Apple UI, screenshot and parity checks run after the merge.")
    else:
        raise ValueError(f"Unknown CI layer {layer}")

    for key in (*PLATFORMS, "apple_deferred", "apple_post"):
        if flags.get(key) not in ("true", "false"):
            errors.append(f"Missing or invalid classification for {key}")
    if event in ("schedule", "workflow_dispatch") and any(flags.get(key) != "true" for key in PLATFORMS):
        errors.append("A full run must select every platform")
    if event in ("push", "schedule", "workflow_dispatch") and flags.get("apple") != flags.get("apple_post"):
        errors.append("Apple builds must include post-merge checks on main")
    if flags.get("apple_post") == "true" and flags.get("apple") != "true":
        errors.append("Apple UI checks require Apple builds")
    for job in sorted(required | results.keys()):
        result = results.get(job, "missing")
        if preview and job in POST:
            continue
        if result != "success" and (job in required or result != "skipped"):
            errors.append(f"{job} = {result}")
    return errors, notes


def self_test():
    flags = dict.fromkeys((*PLATFORMS, "apple_deferred", "apple_post"), "false")
    builds = dict.fromkeys(("changes", "ui-rules", "parity-static", "third-party-notices", *COMPILE), "success")
    post = dict.fromkeys(("changes", "build-summary", *POST), "success")
    apple = dict(flags, apple="true")
    full = dict(flags, **dict.fromkeys(PLATFORMS, "true"), apple_post="true")
    preview = dict(apple, apple_post="true")
    assert not evaluate("build", "pull_request", preview, builds)[0]
    assert not evaluate("build", "merge_group", apple, builds)[0]
    for job in builds:
        assert evaluate("build", "pull_request", apple, dict(builds, **{job: "skipped"}))[0]
    base = dict.fromkeys(("changes", "ui-rules", "parity-static"), "success")
    assert not evaluate("build", "pull_request", flags, base)[0]
    for flag, jobs in PLATFORMS.items():
        selected = dict(flags, **{flag: "true"})
        complete = {**base, "third-party-notices": "success", **dict.fromkeys(jobs, "success")}
        assert not evaluate("build", "pull_request", selected, complete)[0]
        for job in jobs:
            assert evaluate("build", "pull_request", selected, {**complete, job: "skipped"})[0]
    deferred = dict(flags, apple_deferred="true")
    assert not evaluate("build", "pull_request", deferred, {**base, "third-party-notices": "success"})[0]
    assert evaluate("build", "merge_group", deferred, builds)[0]
    assert evaluate("post", "push", apple, post)[0]
    assert evaluate("post", "merge_group", apple, dict(post, **{"build-summary": "failure"}))[0]
    for job in POST:
        failed = dict(post, **{job: "failure"})
        assert not evaluate("post", "pull_request", full, failed)[0]
        for event in ("push", "schedule", "workflow_dispatch"):
            assert not evaluate("post", event, full, post)[0]
            assert evaluate("post", event, full, failed)[0]
            assert evaluate("post", event, full, dict(post, **{job: "skipped"}))[0]
            assert evaluate("post", event, full, {k: v for k, v in post.items() if k != job})[0]


def main():
    layer = sys.argv[1]
    if layer == "--self-test":
        self_test()
        return
    needs = json.loads(os.environ["RESULTS"])
    results = {job: info["result"] for job, info in needs.items()}
    for job, result in sorted(results.items()):
        print(f"{job}={result}")
    errors, notes = evaluate(layer, os.environ["GITHUB_EVENT_NAME"], needs["changes"]["outputs"], results)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
        for note in notes:
            print(f"- {note}", file=summary)
            print(("::warning::" if "optional PR preview" in note else "") + note)
        for error in errors:
            print(f"- Failed check: {error}", file=summary)
            print(f"::error::{error}")
    if errors:
        sys.exit(1)


if __name__ == "__main__":
    main()
