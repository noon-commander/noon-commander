# 0173. CI runs again the jobs that got no runner

- Status: Accepted
- Date: 2026-12-12
- Amends: [ADR 0013](0013-just-task-runner.md)

## Context

GitHub cancels a job that no hosted runner takes within about 15 minutes, with the annotation "The job was not acquired by Runner of type hosted even after multiple attempts". When macOS runners run short, as they have for weeks, a job of CI on macOS may end so, before any step, and the run fails; on 2026-12-11, `ci (macOS)` did, and passed once run again by hand. No setting of a workflow waits longer: `timeout-minutes` counts from when a runner takes the job. CI has four jobs on macOS since [ADR 0168](0168-ci-builds-every-target-of-a-release.md).

A workflow started by `workflow_run` runs when another ends, with a token that can write, which can re-run its failed jobs. zizmor counts the trigger as dangerous, as such a workflow can run code from a fork's pull request with that token.

## Decision

- **`.github/workflows/rerun.yml` re-runs a run of `CI` whose failed jobs all got no runner**, once, for those jobs alone (`gh run rerun --failed`), when the run ends without passing.
  - A failed job counts as having got no runner when its annotations say it was not acquired. One that ran, or was cancelled for another reason, as by a newer run, leaves the run as it is.
  - Only attempt 1 is looked at, so a run is re-run once at most, and not after a re-run by hand: a shortage that lasts fails the run, about half an hour after it started.
  - A run with a newer one of the same branch and event is left as it is: the re-run would join the concurrency group of `ci.yml` and cancel the newer run. The branch stands in for the group, which is by ref; pull requests from forks whose branches share a name, as `main`, may leave one another to a re-run by hand.
- **It checks nothing out, and runs nothing of the run it looks at**; it takes only its ID, workflow, branch, and event, through the environment. Its job alone has a token that can write, `actions: write` to re-run, and `checks: read` for the annotations. zizmor is told to ignore the trigger, on its line.
- **Runs of `release.yml` are re-run by hand**: `workflow_run` does not see the `ci.yml` it calls, and a release is started by hand anyway. A draft waits for a re-run of its failed jobs, with no tag to delete.
- `rerun.yml` is no check and runs no recipe, the second exception to ADR 0013 after `release.yml`.

## Consequences

- A run of CI that failed only for want of a runner goes green with no one to re-run it, unless runners stay short for its second attempt as well.
- A run of a fork's pull request is re-run too, with the token it had: the re-run gets no more than the first attempt.
- `rerun.yml` runs after every run of CI, a few seconds on Linux; on a run that passed, its job is skipped.
- It works from `main` only, as `workflow_run` takes the file from the default branch.
