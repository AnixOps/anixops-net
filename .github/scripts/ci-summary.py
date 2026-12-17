"""Require every selected CI job. macOS jobs run only in the nightly run (a dispatch with nightly=true on main) and in release validation."""

import json
import os
import sys

COMPILE = {"swift", "apple-ios-runtime", "ios-xcode-build", "apple-release-compile"}
# The post-merge Apple jobs: UI tests, screenshot comparisons and the feature-parity gates.
POST = {
    "apple-mac-ui-tests", "apple-mac-sidebar", "apple-mac-screenshots", "apple-mac-parity",
    "apple-ios-screenshots-shoot", "apple-ios-screenshots", "apple-ios-tests", "apple-ios-parity",
}
PLATFORMS = {
    "rust": {"rust-linux", "rust-deps"},
    "windows": {"windows"},
    "windows_native": {"windows-native"},
    "linux_native": {"linux-native", "linux-mesh-paths"},
    "android_native": {"android-native", "android-native-smoke"},
    "apple": COMPILE,
}
FLAGS = (*PLATFORMS, "apple_post", "apple_post_verified")
NIGHTLY_NOTE = "Apple builds and UI checks run nightly and for releases."


def evaluate(layer, event, flags, results, ref=""):
    errors, notes = [], []
    required = {"changes"}
    # A dispatch on a branch that is not main or release/* is classified like a pull request (changed paths only).
    branch_run = event == "workflow_dispatch" and ref != "refs/heads/main" and not ref.startswith("refs/heads/release/")
    # A nightly run (a dispatch with nightly=true on main; main() passes it as the event "nightly") may skip the post-merge jobs when an earlier run on the same commit already passed them
    # (ci.yml, "Classify changed paths"); it says so with apple_post_verified.
    verified = event == "nightly" and flags.get("apple_post_verified") == "true"
    if layer == "build":
        required.update({"ui-rules", "parity-static"})
        for flag, jobs in PLATFORMS.items():
            if flags.get(flag) == "true":
                required.update(jobs)
        if any(flags.get(key) == "true" for key in ("rust", "apple", "android_native")):
            required.add("third-party-notices")
        if flags.get("apple") != "true":
            notes.append(NIGHTLY_NOTE)
    elif layer == "post":
        required.add("build-summary")
        if flags.get("apple_post") == "true":
            required.update(POST)
        elif verified:
            notes.append("Post-merge Apple jobs skipped: this commit already passed them in an earlier run on main.")
        else:
            notes.append(NIGHTLY_NOTE)
    else:
        raise ValueError(f"Unknown CI layer {layer}")

    for key in FLAGS:
        if flags.get(key) not in ("true", "false"):
            errors.append(f"Missing or invalid classification for {key}")
    if event == "nightly" or (event == "workflow_dispatch" and not branch_run):
        if any(flags.get(key) != "true" for key in PLATFORMS):
            errors.append("A full run must select every platform")
    if event in ("pull_request", "merge_group") or branch_run:
        if flags.get("apple") != "false" or flags.get("apple_post") != "false":
            errors.append("No macOS job runs on a pull request, in the merge queue or on a feature branch")
    if flags.get("apple_post_verified") == "true" and (event != "nightly" or flags.get("apple_post") != "false"):
        errors.append("Only a nightly run can skip the post-merge checks as already verified")
    # An ordinary push to main selects no Apple job; a release run (nightly, release candidate, release/**) selects both.
    if flags.get("apple") != flags.get("apple_post") and not verified:
        errors.append("Apple builds must include the post-merge checks")
    if flags.get("apple_post") == "true" and flags.get("apple") != "true":
        errors.append("Apple UI checks require Apple builds")
    for job in sorted(required | results.keys()):
        result = results.get(job, "missing")
        if result != "success" and (job in required or result != "skipped"):
            errors.append(f"{job} = {result}")
    return errors, notes


def self_test():
    flags = dict.fromkeys(FLAGS, "false")
    base = dict.fromkeys(("changes", "ui-rules", "parity-static"), "success")
    feature = "refs/heads/feature"
    main_ref = "refs/heads/main"
    full = dict(flags, **dict.fromkeys(PLATFORMS, "true"), apple_post="true")
    every = set().union(*PLATFORMS.values())
    builds = dict.fromkeys(("changes", "ui-rules", "parity-static", "third-party-notices", *every), "success")
    post = dict.fromkeys(("changes", "build-summary", *POST), "success")

    # Pull request, merge queue, ordinary push, branch dispatch: no Apple job, and none is required.
    for event, ref in (("pull_request", ""), ("merge_group", ""), ("push", main_ref), ("workflow_dispatch", feature)):
        for flag, jobs in PLATFORMS.items():
            if flag == "apple":
                continue
            selected = dict(flags, **{flag: "true"})
            complete = {**base, "third-party-notices": "success", **dict.fromkeys(jobs, "success")}
            errors, notes = evaluate("build", event, selected, complete, ref)
            assert not errors and NIGHTLY_NOTE in notes, (event, flag, errors)
            for job in jobs:
                assert evaluate("build", event, selected, {**complete, job: "skipped"}, ref)[0]
        assert not evaluate("build", event, flags, base, ref)[0]
        errors, notes = evaluate("post", event, flags, {"changes": "success", "build-summary": "success"}, ref)
        assert not errors and NIGHTLY_NOTE in notes
    # The Apple flags can never be set there (the label ci:apple and Apple paths no longer matter).
    for event in ("pull_request", "merge_group"):
        assert evaluate("build", event, dict(flags, apple="true"), builds)[0]
        assert evaluate("build", event, full, builds)[0]
    assert evaluate("build", "workflow_dispatch", dict(flags, apple="true"), builds, feature)[0]
    # An ordinary push to main must not have selected only part of the Apple layer.
    assert evaluate("build", "push", dict(flags, apple="true"), builds, main_ref)[0]

    # Full runs (nightly run, release dispatch, release-candidate push) require every compile and post job.
    for event, ref in (("nightly", main_ref), ("workflow_dispatch", main_ref), ("workflow_dispatch", "refs/heads/release/1.3"), ("push", "refs/heads/release/1.3")):
        assert not evaluate("build", event, full, builds, ref)[0]
        for job in builds:
            assert evaluate("build", event, full, dict(builds, **{job: "skipped"}), ref)[0]
            assert evaluate("build", event, full, dict(builds, **{job: "failure"}), ref)[0]
        assert not evaluate("post", event, full, post, ref)[0]
        for job in POST:
            assert evaluate("post", event, full, dict(post, **{job: "failure"}), ref)[0]
            assert evaluate("post", event, full, dict(post, **{job: "skipped"}), ref)[0]
            assert evaluate("post", event, full, {k: v for k, v in post.items() if k != job}, ref)[0]
        assert evaluate("post", event, full, dict(post, **{"build-summary": "failure"}), ref)[0]
    for event in ("nightly", "workflow_dispatch"):
        assert evaluate("build", event, dict(full, windows="false"), builds, main_ref)[0]
    # A release-candidate push to main selects both layers like a dispatch.
    assert not evaluate("post", "push", full, post, main_ref)[0]
    assert evaluate("post", "push", full, dict(post, **{"apple-ios-tests": "skipped"}), main_ref)[0]

    # A nightly run that skipped the post-merge jobs because an earlier run passed them: only with the verified flag.
    verified = dict(full, apple_post="false", apple_post_verified="true")
    skipped = dict(post, **dict.fromkeys(POST, "skipped"))
    assert not evaluate("post", "nightly", verified, skipped)[0]
    assert not evaluate("build", "nightly", verified, builds)[0]
    assert evaluate("build", "nightly", verified, dict(builds, swift="failure"))[0]
    assert evaluate("post", "nightly", dict(verified, apple_post_verified="false"), skipped)[0]
    assert evaluate("post", "push", verified, skipped, main_ref)[0]
    assert evaluate("post", "workflow_dispatch", verified, skipped, main_ref)[0]
    assert evaluate("post", "nightly", verified, dict(skipped, **{"apple-mac-ui-tests": "failure"}))[0]
    assert evaluate("post", "nightly", dict(full, apple_post="false"), skipped)[0]
    # Invalid classification.
    assert evaluate("post", "push", dict(flags, apple_post="true"), post, main_ref)[0]
    assert evaluate("build", "push", {}, base, main_ref)[0]


def main():
    layer = sys.argv[1]
    if layer == "--self-test":
        self_test()
        return
    needs = json.loads(os.environ["RESULTS"])
    results = {job: info["result"] for job, info in needs.items()}
    for job, result in sorted(results.items()):
        print(f"{job}={result}")
    event = os.environ["GITHUB_EVENT_NAME"]
    ref = os.environ.get("GITHUB_REF", "")
    # The nightly run is a dispatch with nightly=true on main (ci.yml sets NIGHTLY); it is judged like the former schedule run.
    if event == "workflow_dispatch" and ref == "refs/heads/main" and os.environ.get("NIGHTLY") == "true":
        event = "nightly"
    errors, notes = evaluate(layer, event, needs["changes"]["outputs"], results, ref)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
        for note in notes:
            print(f"- {note}", file=summary)
            print(note)
        for error in errors:
            print(f"- Failed check: {error}", file=summary)
            print(f"::error::{error}")
    if errors:
        sys.exit(1)


if __name__ == "__main__":
    main()
