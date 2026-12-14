# merge-bot

A polling merge queue for Gitea 28.4. Run with `--gitea-url URL --token-file PATH
--state-dir DIR --cache-dir DIR [--repo owner/name ...] [--poll-interval SECS]`. The
state directory holds each repository's queue and must persist; the cache directory
holds the Git repositories the bot builds queue branches in, and can be lost. The interval defaults
to 30 seconds. Without `--repo`, the bot checks for opted-in repositories it can
push to at startup and every ten polls. Run at most one bot against each repository.

Opt in on the default branch with `.gitea/merge-bot.toml`:

```toml
strategies = ["rebase", "squash"] # required, nonempty
max_speculative = 5             # optional, positive, defaults to 5
```

The supported Gitea strategies are `merge`, `rebase`, `rebase-merge` and `squash`.
Comment `@<bot-login> <strategy>` on a PR to queue it, or `@<bot-login> cancel`
to remove it. A duplicate enqueue is refused; cancel first to change strategy.
The bot first waits for the PR head's checks without reserving a queue position.
It turns away failed PRs and appends passing PRs to the back of the queue. A
head change in either stage requires a fresh enqueue after review. CI should
report statuses on both the PR head and pushes to `merge-queue/*`, using the
same required status patterns for both. The default branch advances only by a
fast-forward to a tested queue commit.
Beside each `merge-queue/N` the bot keeps `refs/merge-queue/N/base` at the commit
that branch is built on, so `base..merge-queue/N` is exactly what PR N adds.

### Stacked PRs

A PR whose base is the head branch of another open PR in the same repository is
stacked on that PR, its parent; the chain of parents must reach the default
branch. The child may come from a fork, but its parent cannot, since a fork's
branch cannot be a base. A stacked PR may be queued before its parent: it waits
for its PR checks and for its parent to join, then joins behind it, so a parent
is always ahead of its children and lands first. Its queue commit is built on
its parent's from only its own commits, those past the parent's head when it was
queued, which are what Gitea shows for it. Move to front takes a PR's queued
parents with it, ahead of it.

Each child records its parent's head. The bot refuses a child that is not based
on that head, and turns away or removes a child whose parent's head changed,
whose parent was closed without merging, or whose parent left the queue in any
way other than landing; the comment names the parent and why it left. A child
queued to `merge` lands its parent's original commits, so it is refused on a
parent queued to anything else, and removed if its parent's commits otherwise
reach the default branch rewritten.

Gitea's merge API only marks a PR merged into its own base, so a child lands
once Gitea has retargeted it to the default branch. Gitea does that when it
deletes the landed parent's branch, which the bot only does with **Delete pull
request branch after merge by default** enabled and Gitea's
`RETARGET_CHILDREN_ON_MERGE` (the default), so stacked PRs are refused
without the former. If the parent's branch is kept, for example because it is
protected, the child is removed and must be retargeted and queued again. Gitea
re-evaluates approvals against the default branch when it retargets, so the
landing re-check judges the child by the default branch's rules. It ignores
Gitea's conflict check there, which still compares the parent's original
commits with the rewritten ones that landed.

### Gitea setup and authorization

Use a dedicated bot account with a token scoped to `write:repository`,
`write:issue`, `read:user`, and `read:organization` (team lookups). Give it repo
admin access for reading protections and collaborator permissions and for
managing its webhooks; it does not need to be an instance administrator. Enable manual merges; the bot needs no
other merge style, so disable them all to leave the queue as the only way to
merge. Configure the protection of the default branch so only the bot can push
to it. The bot also
needs to be able to mark PRs merged. Reserve `merge-queue/*` and `refs/merge-queue/*` for the bot. Use
HTTPS outside of local testing. Git receives credentials in `http.extraHeader`.

### Webhooks

With the web UI enabled, the bot reacts to Gitea webhooks instead of waiting
for the next poll, and webhooks need no manual setup. At startup and in every
discovery round it creates or corrects its own webhook on each served
repository, delivering PR, PR comment, PR sync, status and default-branch push
events to `PUBLIC_URL/webhook`, and it deletes the webhook from a repository it
stops serving. It generates the webhook secret once and keeps it in
`STATE_DIR/webhook-secret`. Gitea's API neither returns a webhook's secret nor
changes it, so the webhook's name carries a fingerprint of the secret and a
webhook with another fingerprint is replaced. A delivery with a valid
`X-Gitea-Signature` only wakes the poll of its repository, which reads
everything from the API as usual; polling continues to catch missed deliveries.

Gitea delivers webhooks to public addresses only, unless its
`[security] ALLOWED_HOST_LIST` allows the target. If the public URL resolves to
a private address from the Gitea host, add that address, a CIDR range containing
it, or a named range such as `private` to the list.

Gitea's merge API cannot check whether an arbitrary commenter could merge a PR:
`GET .../pulls/{n}/merge` only reports whether it merged, and the branch API's
`user_can_merge` refers to the authenticated bot. The bot uses Gitea's effective
protection rule, the comment author's API identity, the collaborator permission
endpoint, and merge-whitelist usernames and team memberships. It requires an
open, mergeable, non-draft PR on the default branch, or stacked, and a strategy
enabled in the TOML. It checks these rules at enqueue and again before pushing
main, including that the PR head and base still match what was queued.

The bot counts at most one current official, non-stale, non-dismissed approval
per reviewer. Gitea's `official` review flag determines reviewer eligibility,
including the approval allowlist. It enforces blocking changes requested and
outstanding official review requests when configured. It does not grant admin
or bypass-list overrides, count stale approvals, or support signed-commit,
protected-file, or code-owner constraints. Unknown protection fields fail closed.
When outdated branches are blocked, the original PR, or the bottom of its stack,
must contain the default branch tip at enqueue. At landing the tested queue
commit already contains the current tip, so the original PR's ancestry is not
checked again.

Each configured status context glob must match at least one status, and all
latest matching statuses must pass. Without required contexts, the combined
status must be `success` with at least one status. A queue commit on which a
required context has no status at all 12 hours after it was built leaves the
queue, so a check that is never going to report cannot block it. Authorization and the Git push
are separate requests; restricting writes to the default branch to this bot is
part of the deployment contract.

### Git and recovery

Rebase strategies replay only non-merge commits. A two-parent merge is skipped
if a clean merge of its original parents reproduces its tree exactly; other
merges are rejected rather than risking the loss of merge edits or conflict
resolutions. Replayed commits preserve their original author, message and
`change-id` header, and lose invalidated signatures.
A squash uses the PR poster as author and the oldest PR commit's `change-id`
(or the oldest commit carrying one if earlier commits lack it); it has no such
header if none of the PR commits do. Original commits in a merge keep their IDs;
the merge commit itself gets none.

Queue state and a bare Git repository live under `STATE_DIR/<owner>/<name>/`.
State updates use atomic rename. If `queue.json` is missing, the bot restores
waiting PRs, queue order and any recorded outcomes from its own acknowledgements,
and refreshes existing queue refs before using any queue CI results. Older
acknowledgements still restore queued PRs, but did not record journey details.

The web UI shows each PR's retained attempts and the last 24 hours of outcomes
per repository. Full history keeps up to 300 outcomes per repository, including
those older than 24 hours, and uses the same access check as the queue.
Repository admins can use **Move to front** on the repository queue page to
prioritize a queued PR, behind any landing already in progress. The bot rebuilds
the speculative chain in the new order, posts who moved the PR on Gitea and
shows the move in the PR's timeline. PRs still waiting for head checks have no
position to move. The new order is only in `queue.json`: recovery from comments
restores the original admission order.
