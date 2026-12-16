"""Require every selected CI job, keeping optional Apple previews off the PR critical path."""

import json
import os
import sys

COMPILE = {"swift", "apple-ios-runtime", "ios-xcode-build", "apple-release-compile"}
# The post-merge jobs of each Apple platform. A pull request preview or a feature-branch dispatch can be scoped to one
# platform (ci-apple-scope.sh); everything else runs both.
MAC_POST = {"apple-mac-ui-tests", "apple-mac-sidebar", "apple-mac-screenshots", "apple-mac-parity"}
IOS_POST = {"apple-ios-screenshots-shoot", "apple-ios-screenshots", "apple-ios-tests", "apple-ios-parity"}
POST = MAC_POST | IOS_POST
PLATFORMS = {
    "rust": {"rust-linux", "rust-deps"},
    "windows": {"windows"},
    "windows_native": {"windows-native"},
    "linux_native": {"linux-native"},
    "android_native": {"android-native", "android-native-smoke"},
    "apple": COMPILE,
}


def scoped_post(flags):
    """The post-merge jobs this run selected: a platform whose flag is false was scoped out."""
    jobs = set()
    if flags.get("apple_post_mac") == "true":
        jobs |= MAC_POST
    if flags.get("apple_post_ios") == "true":
        jobs |= IOS_POST
    return jobs


def evaluate(layer, event, flags, results, ref=""):
    errors, notes = [], []
    required = {"changes"}
    preview = layer == "post" and event == "pull_request"
    # A dispatch on a branch that is not main or release/* is classified like a pull request (changed paths only).
    # Only main, release/* and the schedule are full runs.
    branch_run = event == "workflow_dispatch" and ref != "refs/heads/main" and not ref.startswith("refs/heads/release/")
    full_run = event in ("push", "schedule", "workflow_dispatch") and not branch_run
    # A schedule run may skip the post-merge jobs when an earlier run on the same commit already passed them
    # (ci.yml, "Classify changed paths"); it says so with apple_post_verified.
    verified = event == "schedule" and flags.get("apple_post_verified") == "true"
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
            selected = scoped_post(flags)
            for job in sorted(POST):
                if results.get(job) == "skipped" and job not in selected:
                    notes.append(f"{job} skipped by scope (the change touches only the other Apple platform)")
                elif results.get(job) != "success":
                    notes.append(f"{job} = {results.get(job, 'missing')} (optional PR preview)")
        elif flags.get("apple_post") == "true":
            required.update(scoped_post(flags))
        elif verified:
            notes.append("Post-merge Apple jobs skipped: this commit already passed them in an earlier run on main.")
        elif event == "merge_group":
            notes.append("Apple UI, screenshot and parity checks run after the merge.")
    else:
        raise ValueError(f"Unknown CI layer {layer}")

    for key in (*PLATFORMS, "apple_deferred", "apple_post", "apple_post_mac", "apple_post_ios", "apple_post_verified"):
        if flags.get(key) not in ("true", "false"):
            errors.append(f"Missing or invalid classification for {key}")
    if event == "schedule" or (event == "workflow_dispatch" and not branch_run):
        if any(flags.get(key) != "true" for key in PLATFORMS):
            errors.append("A full run must select every platform")
    if flags.get("apple_post_verified") == "true" and (event != "schedule" or flags.get("apple_post") != "false"):
        errors.append("Only a schedule run can skip the post-merge checks as already verified")
    if full_run and flags.get("apple") != flags.get("apple_post") and not verified:
        errors.append("Apple builds must include post-merge checks on main")
    if branch_run and flags.get("apple") != flags.get("apple_post"):
        errors.append("Apple builds must include post-merge checks on a dispatched branch")
    # Scoping applies to pull request previews and branch dispatches only; main and release/* always run both platforms.
    both = (flags.get("apple_post_mac"), flags.get("apple_post_ios")) == (flags.get("apple_post"),) * 2
    if event not in ("pull_request", "workflow_dispatch") or (event == "workflow_dispatch" and not branch_run):
        if not both:
            errors.append("Only a pull request or a branch dispatch can scope the post-merge checks to one platform")
    if flags.get("apple_post") == "false" and "true" in (flags.get("apple_post_mac"), flags.get("apple_post_ios")):
        errors.append("A platform cannot select post-merge checks without apple_post")
    if flags.get("apple_post") == "true" and not scoped_post(flags):
        errors.append("apple_post selects no platform")
    if flags.get("apple_post") == "true" and flags.get("apple") != "true":
        errors.append("Apple UI checks require Apple builds")
    for job in sorted(required | results.keys()):
        result = results.get(job, "missing")
        if preview and job in POST:
            continue
        if result != "success" and (job in required or result != "skipped"):
            errors.append(f"{job} = {result}")
    return errors, notes


def base_results():
    return dict.fromkeys(("changes", "ui-rules", "parity-static"), "success")


def self_test():
    flags = dict.fromkeys((*PLATFORMS, "apple_deferred", "apple_post", "apple_post_mac", "apple_post_ios", "apple_post_verified"), "false")
    builds = dict.fromkeys(("changes", "ui-rules", "parity-static", "third-party-notices", *COMPILE), "success")
    post = dict.fromkeys(("changes", "build-summary", *POST), "success")
    apple = dict(flags, apple="true")
    full = dict(flags, **dict.fromkeys(PLATFORMS, "true"), apple_post="true", apple_post_mac="true", apple_post_ios="true")
    preview = dict(apple, apple_post="true", apple_post_mac="true", apple_post_ios="true")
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
    main_ref = "refs/heads/main"
    for event in ("push", "workflow_dispatch"):
        assert not evaluate("post", event, full, post, main_ref)[0]
        assert evaluate("post", event, full, dict(post, **{"apple-ios-tests": "skipped"}), main_ref)[0]
    # A schedule run that skipped the post-merge jobs because an earlier run passed them: only with the verified flag.
    verified = dict(full, apple_post="false", apple_post_mac="false", apple_post_ios="false", apple_post_verified="true")
    skipped = dict(post, **dict.fromkeys(POST, "skipped"))
    assert not evaluate("post", "schedule", verified, skipped)[0]
    assert evaluate("post", "schedule", dict(verified, apple_post_verified="false"), skipped)[0]
    assert evaluate("post", "push", verified, skipped)[0]
    assert evaluate("post", "schedule", verified, dict(skipped, **{"apple-mac-ui-tests": "failure"}))[0]
    # Scoped runs (pull request preview, branch dispatch): the platform scoped out is skipped by scope, not a failure.
    mac_only = dict(preview, apple_post_ios="false")
    ios_only = dict(preview, apple_post_mac="false")
    only_mac_ran = dict(post, **dict.fromkeys(IOS_POST, "skipped"))
    errors, notes = evaluate("post", "pull_request", mac_only, only_mac_ran)
    assert not errors and all("skipped by scope" in n for n in notes) and len(notes) == len(IOS_POST)
    assert not evaluate("post", "pull_request", ios_only, dict(post, **dict.fromkeys(MAC_POST, "skipped")))[0]
    feature = "refs/heads/feature"
    assert not evaluate("post", "workflow_dispatch", mac_only, only_mac_ran, feature)[0]
    assert evaluate("post", "workflow_dispatch", mac_only, dict(only_mac_ran, **{"apple-mac-sidebar": "failure"}), feature)[0]
    assert evaluate("post", "workflow_dispatch", mac_only, dict(only_mac_ran, **{"apple-mac-sidebar": "skipped"}), feature)[0]
    # A branch dispatch is not a full run: it needs no platform beyond its own paths; no Apple paths means no post jobs.
    docs_branch = dict(flags, rust="true")
    assert not evaluate("build", "workflow_dispatch", docs_branch, {**base_results(), "rust-linux": "success", "rust-deps": "success", "third-party-notices": "success"}, feature)[0]
    assert not evaluate("post", "workflow_dispatch", docs_branch, {"changes": "success", "build-summary": "success"}, feature)[0]
    assert evaluate("post", "workflow_dispatch", docs_branch, {"changes": "success", "build-summary": "success"}, main_ref)[0]
    # Scoping is for previews and branch dispatches only.
    assert evaluate("post", "push", mac_only, only_mac_ran, main_ref)[0]
    assert evaluate("post", "workflow_dispatch", mac_only, only_mac_ran, main_ref)[0]
    assert evaluate("post", "pull_request", dict(preview, apple_post_mac="false", apple_post_ios="false"), post)[0]
    assert evaluate("post", "pull_request", dict(flags, apple_post_mac="true"), post)[0]


def main():
    layer = sys.argv[1]
    if layer == "--self-test":
        self_test()
        return
    needs = json.loads(os.environ["RESULTS"])
    results = {job: info["result"] for job, info in needs.items()}
    for job, result in sorted(results.items()):
        print(f"{job}={result}")
    errors, notes = evaluate(
        layer, os.environ["GITHUB_EVENT_NAME"], needs["changes"]["outputs"], results, os.environ.get("GITHUB_REF", "")
    )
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
