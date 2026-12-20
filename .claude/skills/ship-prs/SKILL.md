---
name: ship-prs
description: |
  How this repo lands work: merging PRs and waiting on checks, stacked PRs with gh stack,
  worktree agents, forked /code-review rounds, rebasing and conflict fixes, and long
  `just ci` or `gh run watch` calls. Use before merging, stacking, rebasing or handing
  review fixes back to an agent.
---

# Shipping PRs

```bash
# Merging PRs: gate on parsed `gh pr checks` output showing zero pending/failed —
# `--watch` exits 0 when it races a run that hasn't registered yet
# After `gh run watch` exits, `all-checks` can still read pending for a few seconds: poll `gh pr checks` until nothing is pending
# Run `gh pr merge <N> --squash --delete-branch` as its own command; from inside the branch's
# worktree it leaves the local branch, so remove the worktree and `git branch -D` from the main checkout
# Run from another checkout, it removes the branch's worktree and local branch itself: join cleanup steps with `;`, not `&&`
# Agent worktrees live in .claude/worktrees/ and stay locked while the agent's process lives:
# `git worktree unlock <path>` before `git worktree remove --force <path>`
# Review fixes go back to the worktree agent that wrote the branch (a message to its name resumes it with its context),
# as a numbered list that says which commit of the stack each fix folds into
# A branch stacked on a squash-merged PR: `git rebase --onto origin/main origin/<merged-branch>`
# `/code-review <branch>` can leave that branch's worktree on a detached HEAD: check it out again
# A forked `/code-review <branch>` runs in the session's current directory: start it from that branch's worktree so it can run the tests
# A forked `/code-review` that answers `(none)` found nothing
# Parallel agent branches: cherry-pick each onto a branch from main, merge one at a time, rebase the next and
# rerun `just ci`; a struct that gained a field on one branch breaks a full struct literal on another
# Tell a worktree agent to build with `--locked` and leave `Cargo.lock` alone; a lockfile bump rides into a feature commit otherwise
# After review fixes that add a section or move a judgment into shared code, run a second, lighter `/code-review` round
# Conflicts use diff3 markers (`merge.conflictstyle=diff3`): a scripted resolution must drop the `|||||||` base section too
# PRs from one session that share files (`base.html`, `view.rs`, `vehicle_detail.rs`, CLAUDE.md) go up as a stack, not as
# independent PRs: build each branch on the one below, then `gh stack init <lower> <upper>`, `gh stack link <lower-pr> <upper-pr>`
# and `gh stack merge <top-pr> --yes --squash`; the merge leaves the remote branches, so `git push origin --delete` them after
# Merging the bottom PR of a registered stack makes GitHub rebase the upper branches onto `main` and retarget the next PR:
# `git fetch`, then move each local branch to its remote head before committing to it
# After rebasing one branch onto another, a read one adds meets the data the other adds (a renewal on the milestone page):
# `just ci` runs the seed tests that catch it, so read a failure there as a rule to decide and not as a count to update
# A conflict inside a tool `description` is a rewrapped string: take one side, add the other side's sentence, and run `just fmt`
# A new key on a serialized read fails the tests that pin the whole reply (`serde_json::json!({...})`); update them with the key
# A script that inserts a function above another inserts it above that function's `///` lines, or the doc attaches to the new function
# An agent that amends after a forked `/code-review` can commit on the detached HEAD the review left, off its branch: before trusting
# its hand-back, run `git grep <a name the fix adds> refs/heads/<branch>`, and carry a stranded fix over with
# `git diff <branch> <stranded-commit> | git apply --3way`
# While several agents build at once, `just ci` passes the 600 s foreground limit: start it in the background and read target/ci.log
# A stack of more than two PRs: list every PR number bottom to top in one `gh stack link --remote origin <n>...`; sending the
# list again with new numbers at its end appends them
# Rebasing a branch that adds a migration onto another that adds one: give it the next number, raise its test's `BEFORE` count,
# and keep both branches' sentences in the Migrations paragraph of `.claude/rules/domain-library.md` and one "new migrations go after" line
# A branch that adds an MCP tool adds its name to `EXPECTED_TOOLS` in `glovebox-mcp/tests/reads.rs`; a rebase onto another
# such branch keeps both sets of names
# Read an implementer's commit message before pushing its branch: the comment rules apply to it, and a message says what the
# code does, never what it did before
# After a whole stack is squash-merged, `git diff --quiet origin/main <top-branch>` proves `main` holds the tree that was reviewed
# When that diff is not empty, read `git diff --stat`: a dependency bump merged meanwhile changes only `Cargo.lock`
# `gh run watch` on `main` after a stack merge can outlast the 600 s foreground limit: start it in the background
```
