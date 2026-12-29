# Mutation testing

[cargo-mutants](https://mutants.rs/) changes one expression at a time in
critical protocol code and runs tests of that crate. A change that no test
notices marks code the tests do not check. This measures the tests; it says
nothing about protocol parity or line coverage.

The `Mutation testing` workflow runs every Wednesday on `main`. It is advisory:
it is not a required check, opens no issues or comments, and stays green when
mutations survive. It turns red only when its evidence cannot be trusted: the
seeded self-test, the unmutated tests or the tool failed, or nothing ran.

## Run it locally

```sh
cargo install --locked cargo-mutants@27.1.0
make mutation-check
python3 tools/scripts/ci_mutation.py --week <week> --package reticulum-rs-core
```

The last form repeats a published sample; `week` is in its report. The source
tree is copied, so your checkout is not changed. `--in-place` reuses `target/`
and is meant for CI.

## Scope and budget

`tools/mutation/scope.json` pins the tool and lists the files, sample size and
time budget of each crate. Each week takes the next equal share of the
mutations, so every one is tried in turn. When a budget ends, the run stops and
is reported as `incomplete`, with the mutations it did not reach.

Add a file only when its tests are fast and stable. The two budgets have to fit
the job limit; `test_ci_mutation.py` checks that.

## Read the report

The job summary shows the numbers. The artifact holds `report.json`, with the
commit, tool versions, commands and samples, and the log of each mutation.

| Result | Meaning |
| --- | --- |
| Killed | A test failed, so the tests check this code |
| Surviving | All tests still passed |
| Unviable | The change did not compile |
| Timed out | The tests did not finish; not counted as detected |
| Skipped | In scope, but outside this week's sample |
| Not executed | In the sample, but the budget ended first |

The score is killed / (killed + surviving) for that sample only. No target is
set for it.

A survivor is a hint, not a defect: some changes do not alter behavior, and
only the tests that the scope names are run, not those of other crates. When
one shows a real gap, add the missing assertion in an ordinary pull request.
