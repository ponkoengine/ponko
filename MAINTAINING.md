# Maintaining Ponko

Procedures for maintainers, and for anyone whose change touches the
dependencies. A first contribution needs none of this:
[CONTRIBUTING.md](CONTRIBUTING.md) is the place to start. How a release is
cut is in [RELEASING.md](RELEASING.md); who decides and who merges is in
[GOVERNANCE.md](GOVERNANCE.md).

- [Dependency audit](#dependency-audit)
- [Nightly runs on maintainer machines](#nightly-runs-on-maintainer-machines)

## Dependency audit

[`deny.toml`](deny.toml) holds the policy that [cargo-deny](https://github.com/EmbarkStudios/cargo-deny)
checks: allowed licenses, security advisories (the RustSec database), banned
and duplicate crates, and allowed sources (crates.io only). Run it on any
pull request that changes `Cargo.toml`, `Cargo.lock` or `deny.toml`;
maintainers also run it on `main` from time to time (and before a release),
since new advisories appear without any change here:

```sh
cargo install --locked cargo-deny --version 0.20.2   # once; the pinned version
cargo deny --locked check -D warnings
```

When it fails, the output names the crate and the dependency chain that
brought it in:

- **A license is not allowed** (`licenses`). Prefer a dependency with an
  allowed license. The list in `deny.toml` is what the C library's
  third-party notices can carry; adding a license is a maintainer decision:
  say in the pull request why it is acceptable for the release archives.
  A crate that declares no license is refused by the notices too.
- **An advisory** (`advisories`: vulnerability, unmaintained, unsound or
  yanked). Update the dependency, with the smallest bump that fixes it
  (`cargo update -p <crate>`; `cargo tree -i <crate>` shows who needs it), and
  run the full checks. If nothing fixed exists, add an `ignore` entry to
  `deny.toml` with the advisory id and a `reason`: how we reach the crate and
  why that is acceptable, and what ends the exception. Never ignore without a
  reason.
- **A duplicate version** (`bans`). Align versions when you can (a newer
  release of the parent, or `cargo update`). A duplicate a dependency we don't
  control forces gets a `skip` entry with a `reason` naming the dependency
  that needs the old version. Don't skip a duplicate caused by our own
  requirements: update those.
- **A banned crate or a source that is not crates.io.** Both are deliberate:
  the release archives must not need a system TLS stack, and releases build
  from crates.io alone. Change the policy only with a maintainer's agreement.
- **A stale exception** (a warning, an error with `-D warnings`): the
  `skip` or `ignore` entry matches nothing any more. Delete it.

A new advisory found on `main` is handled the same way: fix, or ignore with a
reason, in a pull request.

## Nightly runs on maintainer machines

Use a dedicated `main` checkout on each macOS, Windows, and Linux test
machine. Provision the tools under the scheduler account and configure
authenticated `gh` with permission to manage issues in this repository.
Schedule one invocation per OS and keep the report directories outside the
checkout.

`--publish DIRECTORY` replaces the OS's latest status files in that directory
after each completed run. The file pairs are `macos.json` and `macos.md`,
`windows.json` and `windows.md`, and `linux.json` and `linux.md`. Copy these
files to the website's static assets for its status page. Use the Markdown
table for the README or link to the status page from the README. Use the
UTC completion time to show the age of the result. Keep the raw
`results.json` and `summary.txt` in the machine's private report directory.

`python3 scripts/nightly-issue.py /path/to/results.json` previews the issue
action using the scheduler account's GitHub access. Add `--apply` to
create or update the open issue titled “Nightly checks failing on <OS>”,
or close it when a run passes. A run that executes zero checks publishes
an incomplete status and leaves issues alone. Use full nightly reports for
issue updates.

On macOS and Linux, point the scheduler at a Bash script like this one.
It sends a fresh report to the issue updater even when a check fails.

```sh
#!/usr/bin/env bash
set -euo pipefail
cd /path/to/ponko
test "$(git branch --show-current)" = main
dirty=$(git status --porcelain)
test -z "$dirty"
git pull --ff-only origin main

python=/path/to/python3
reports=/path/to/private/ponko-latest
status=/path/to/public-status-staging
rm -f "$reports/results.json"
result=0
"$python" scripts/run-checks.py --out "$reports" --publish "$status" || result=$?
if test -f "$reports/results.json"; then
  "$python" scripts/nightly-issue.py "$reports/results.json" --apply
fi
exit "$result"
```

On Windows, use a wrapper that initializes the Visual Studio developer
environment, then runs a PowerShell script like this one.

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
Set-Location 'C:/path/to/ponko'
$branch = git branch --show-current
if ($LASTEXITCODE -ne 0 -or $branch -ne 'main') { exit 2 }
$dirty = git status --porcelain
if ($LASTEXITCODE -ne 0 -or $dirty) { exit 2 }
git pull --ff-only origin main
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$reports = 'C:/path/to/private/ponko-latest'
$status = 'C:/path/to/public-status-staging'
$report = Join-Path $reports 'results.json'
if (Test-Path -LiteralPath $report) { Remove-Item -LiteralPath $report }
py -3 scripts/run-checks.py --out $reports --publish $status
$result = $LASTEXITCODE
if (Test-Path -LiteralPath $report) {
  py -3 scripts/nightly-issue.py $report --apply
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
exit $result
```

Configure the scheduler with the needed tool `PATH` and keep stdout and
stderr to diagnose checkout or reporting errors. On a dedicated test host
with an active graphical session, add `--include-windowed` to the runner
invocation to include the windowed lanes.

| Scheduler | Nightly setup |
| --- | --- |
| macOS launchd | Create a per-user LaunchAgent in `~/Library/LaunchAgents`. Set `ProgramArguments` to the absolute Bash and script paths, `StartCalendarInterval` to hour 2 and minute 0, and `StandardOutPath` and `StandardErrorPath` to log files. Load it with `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/org.ponko.checks.plist`. |
| Linux systemd | Create a user service in `~/.config/systemd/user/ponko-checks.service` with `Type=oneshot` and `ExecStart=/bin/bash /absolute/path/to/script`. Create `ponko-checks.timer` with `OnCalendar=*-*-* 02:00:00` and `Persistent=true` in `[Timer]` and `WantedBy=timers.target` in `[Install]`. Run `systemctl --user enable --now ponko-checks.timer`. Use a system service or enable user lingering if it must run after logout. |
| Windows Task Scheduler | Create a daily trigger at 02:00 and use the Visual Studio environment wrapper as the action. Have the wrapper pass through the PowerShell script's exit code. Select “Do not start a new instance” when an invocation overlaps another. |

For the first invocation on each machine, omit `--apply` to check the
revision, environment, skip reasons, public files, and proposed issue
action. Enable issue updates once those match the expected schedule.
