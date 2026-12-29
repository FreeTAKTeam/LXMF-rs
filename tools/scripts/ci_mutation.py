#!/usr/bin/env python3
"""Bounded, advisory mutation testing of critical protocol code (#620).

cargo-mutants changes one expression at a time and runs the crate's own tests.
A surviving change marks code those tests do not check. Every run takes a
deterministic weekly sample of `tools/mutation/scope.json`, stops at a time
budget and writes `target/mutation/report.json`. Survivors never fail the run;
missing or untrustworthy evidence does.
"""
import argparse
import datetime
import json
import os
from pathlib import Path
import re
import shlex
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
SCOPE = ROOT / "tools/mutation/scope.json"
FIXTURE = ROOT / "tools/mutation/fixture"
OUTCOMES = {"CaughtMutant": "killed", "MissedMutant": "surviving",
            "Unviable": "unviable", "Timeout": "timed_out"}
# cargo-mutants: 0 all caught, 2 some missed, 3 some timed out. Anything else is a broken run.
FINISHED = {0, 2, 3}
SCORE = "killed / (killed + surviving); unviable, timed-out, skipped and not-executed mutations are excluded"
COVERAGE = "not measured; mutation counts are not line or branch coverage"


class Broken(RuntimeError):
    """The run cannot be used as evidence."""


def output(args, cwd=ROOT):
    result = subprocess.run(args, cwd=cwd, text=True, capture_output=True, check=False)
    if result.returncode:
        raise Broken(f"{shlex.join(args)} failed: {result.stderr.strip()[-500:]}")
    return result.stdout.strip()


def load_scope(path=SCOPE):
    scope = json.loads(Path(path).read_text())
    if scope.get("version") != 1 or not scope.get("targets"):
        raise Broken("unsupported or empty mutation scope")
    for target in scope["targets"]:
        if not target["files"] or target["sample"] < 1 or target["budget_seconds"] < 1:
            raise Broken(f"invalid scope for {target.get('package')}")
    return scope


def shard_for(total, sample, week):
    """Rotate through ceil(total / sample) equal samples, one a week."""
    count = max(1, -(-total // sample))
    return week % count, count


def mutants_args(target):
    args = ["cargo", "mutants", "--no-config", "--package", target["package"]]
    for pattern in target["files"]:
        args += ["--file", pattern]
    return args


def baseline_tests(log):
    """Tests that really ran in the unmutated tree; zero proves nothing."""
    return sum(int(count) for count in re.findall(r"^test result: ok\. (\d+) passed", log, re.M))


def run_bounded(args, cwd, log, budget):
    """Return the exit code, or None when the budget ended the run."""
    with open(log, "w") as stream:
        process = subprocess.Popen(args, cwd=cwd, stdout=stream, stderr=subprocess.STDOUT,
                                   start_new_session=True)
        try:
            return process.wait(timeout=budget)
        except subprocess.TimeoutExpired:
            # An interrupt lets cargo-mutants stop its tests and restore the source file.
            for stop, grace in ((signal.SIGINT, 30), (signal.SIGKILL, 10)):
                try:
                    os.killpg(process.pid, stop)
                    process.wait(timeout=grace)
                    break
                except ProcessLookupError:
                    process.wait()
                    break
                except subprocess.TimeoutExpired:
                    continue
            return None
        except BaseException:
            os.killpg(process.pid, signal.SIGINT)
            process.wait()
            raise


def read_outcomes(directory):
    """Split cargo-mutants' outcomes into the baseline and one list per result."""
    path = directory / "mutants.out/outcomes.json"
    if not path.is_file():
        raise Broken("cargo-mutants recorded no outcomes")
    baseline, results = None, {name: [] for name in OUTCOMES.values()}
    for row in json.loads(path.read_text())["outcomes"]:
        if row["scenario"] == "Baseline":
            baseline = row
        elif row["summary"] in OUTCOMES:
            results[OUTCOMES[row["summary"]]].append(row["scenario"]["Mutant"]["name"])
        else:
            raise Broken(f"unknown cargo-mutants outcome {row['summary']!r}")
    if baseline is None or baseline["summary"] != "Success":
        raise Broken("the unmutated tests did not pass, so no result means anything")
    log = (directory / "mutants.out" / baseline["log_path"]).read_text(errors="replace")
    tests = baseline_tests(log)
    if not tests:
        raise Broken("the unmutated run executed no tests")
    return tests, results


def run_target(target, week, directory, root=ROOT, in_place=False):
    started = time.monotonic()
    report = {"package": target["package"], "covers": target["covers"], "files": target["files"],
              "budget_seconds": target["budget_seconds"], "status": "broken"}
    try:
        directory.mkdir(parents=True, exist_ok=True)
        base = mutants_args(target)
        total = len(json.loads(output(base + ["--list", "--json"], root)))
        if not total:
            raise Broken("the scope matches no mutations")
        index, count = shard_for(total, target["sample"], week)
        shard = ["--sharding", "round-robin", "--shard", f"{index}/{count}"]
        sample = [row["name"] for row in json.loads(output(base + shard + ["--list", "--json"], root))]
        command = base + shard + ["--no-shuffle", "--minimum-test-timeout", str(target["minimum_test_timeout"]),
                                  "--annotations", "none", "--output", str(directory)]
        if in_place:
            command.append("--in-place")
        command += ["--", *target["test_args"]]
        report.update(command=shlex.join(command), candidates=total, sample_size=len(sample),
                      sample=f"{index + 1} of {count}")
        code = run_bounded(command, root, directory / "console.log", target["budget_seconds"])
        if code is not None and code not in FINISHED:
            raise Broken(f"cargo-mutants exited with {code}; see {directory.name}/console.log")
        tests, results = read_outcomes(directory)
        done = [name for names in results.values() for name in names]
        missing = sorted(set(sample) - set(done))
        if len(done) != len(set(done)) or not set(done) <= set(sample):
            raise Broken("the recorded results do not match the selected sample")
        if not done:
            raise Broken("no mutation was executed")
        if code is not None and missing:
            raise Broken("cargo-mutants finished without a result for every selected mutation")
        counts = {name: len(names) for name, names in results.items()}
        counts.update(skipped=total - len(sample), not_executed=len(missing))
        judged = counts["killed"] + counts["surviving"]
        report.update(status="incomplete" if missing else "complete", baseline_tests=tests, counts=counts,
                      score={"value": round(counts["killed"] / judged, 3) if judged else None,
                             "denominator": judged, "definition": SCORE},
                      surviving=results["surviving"], timed_out=results["timed_out"], not_executed=missing)
    except (Broken, OSError, ValueError, KeyError) as error:
        report["error"] = str(error)
    report["elapsed_seconds"] = round(time.monotonic() - started, 1)
    return report


def environment(pinned):
    actual = output(["cargo", "mutants", "--version"])
    if actual.split()[-1] != pinned:
        raise Broken(f"expected cargo-mutants {pinned}, found {actual}; "
                     f"install it with: cargo install --locked cargo-mutants@{pinned}")
    return {"commit": output(["git", "rev-parse", "HEAD"]),
            "modified_source": bool(output(["git", "status", "--porcelain", "--untracked-files=no"])),
            "rustc": output(["rustc", "--version"]), "cargo": output(["cargo", "--version"]),
            "cargo_mutants": actual}


def self_test(directory):
    """Prove on seeded code that the installed runner separates tested from untested."""
    target = {"package": "fabric-mutation-fixture", "covers": "seeded validation and state transition",
              "files": ["src/lib.rs"], "sample": 1000, "budget_seconds": 120,
              "minimum_test_timeout": 20, "test_args": []}
    report = run_target(target, 0, directory, FIXTURE)
    if report["status"] != "complete":
        raise Broken(f"self-test: {report.get('error', report['status'])}")
    survivors = report["surviving"]
    if not report["counts"]["killed"] or not survivors:
        raise Broken("self-test: expected both killed and surviving mutations")
    wrong = [name for name in survivors if "weakly_tested" not in name]
    if wrong:
        raise Broken("self-test: seeded faults were not detected: " + "; ".join(wrong))
    return report["counts"]


def markdown(report):
    lines = ["## Mutation testing (advisory)", ""]
    source = report.get("source")
    if source:
        changed = " with local changes" if source["modified_source"] else ""
        lines += [f"Commit `{source['commit']}`{changed}, {source['rustc']}, {source['cargo_mutants']}, "
                  f"week {report['week']}.", ""]
    if report.get("error"):
        lines += [f"**Broken run:** {report['error']}", ""]
    for target in report["targets"]:
        lines += [f"### {target['package']}: {target['status']}", "", target["covers"], ""]
        if target.get("error"):
            lines += [f"**Broken run:** {target['error']}", ""]
            continue
        counts, score = target["counts"], target["score"]
        lines += ["| Killed | Surviving | Unviable | Timed out | Skipped | Not executed |",
                  "| --- | --- | --- | --- | --- | --- |",
                  "| " + " | ".join(str(counts[key]) for key in (
                      "killed", "surviving", "unviable", "timed_out", "skipped", "not_executed")) + " |", "",
                  f"Sample {target['sample']}: {target['sample_size']} of {target['candidates']} mutations, "
                  f"{target['elapsed_seconds']} s of a {target['budget_seconds']} s budget. "
                  f"Score {score['value']} over {score['denominator']} ({score['definition']}).", ""]
        for title in ("surviving", "timed_out"):
            if target[title]:
                lines += [f"<details><summary>{title.replace('_', ' ').capitalize()}: {len(target[title])}</summary>", "",
                          *(f"- `{name}`" for name in target[title]), "", "</details>", ""]
    lines += [f"This is a sample, not the whole project. Coverage: {COVERAGE}."]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--self-test", action="store_true", help="only check the installed runner on seeded code")
    parser.add_argument("--week", type=int, help="reproduce this week's sample (default: the current week)")
    parser.add_argument("--package", action="append", help="only this package of the scope; repeatable")
    parser.add_argument("--in-place", action="store_true",
                        help="mutate this checkout instead of a copy, to reuse target/ (CI)")
    parser.add_argument("--output", type=Path, default=ROOT / "target/mutation")
    args = parser.parse_args()
    week = args.week if args.week is not None else datetime.date.today().toordinal() // 7
    directory = args.output.resolve() / datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    report = {"version": 1, "week": week, "coverage": COVERAGE, "targets": []}
    try:
        scope = load_scope()
        report["source"] = environment(scope["cargo_mutants"])
        report["self_test"] = self_test(directory / "self-test")
        if args.self_test:
            print(json.dumps(report["self_test"]))
            return 0
        targets = [t for t in scope["targets"] if not args.package or t["package"] in args.package]
        if not targets:
            raise Broken("no such package in the mutation scope")
        for target in targets:
            print(f"Mutating {target['package']} for up to {target['budget_seconds']} s", flush=True)
            report["targets"].append(run_target(target, week, directory / target["package"], in_place=args.in_place))
    except Broken as error:
        report["error"] = str(error)
    args.output.mkdir(parents=True, exist_ok=True)
    (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    text = markdown(report)
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
            summary.write(text)
    if report.get("error") or any(target["status"] == "broken" for target in report["targets"]):
        return 1
    if os.environ.get("GITHUB_ACTIONS") == "true":
        for target in report["targets"]:
            if target["status"] == "incomplete":
                print(f"::warning::{target['package']}: the budget ended with "
                      f"{target['counts']['not_executed']} mutations not executed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
