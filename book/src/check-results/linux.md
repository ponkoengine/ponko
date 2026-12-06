# Check results: Linux

<!-- Maturity: not a feature. A record of runs of the list of checks on Linux.
     -->

What ran of the list of checks (`scripts/checks.yml`) on Linux, when, on what,
and what came out. Each run adds a section at the top; older runs stay below.
A check that is skipped or needs a person is listed as such, never counted as
passed.

Runs in a container (`scripts/linux-container.sh`, see "Linux in a container"
in [Contributing](../contributing.md#linux-in-a-container)) use Mesa's software
drivers: they say that the engine builds, its tests pass and the games open
windows and play on Linux, not how it behaves on a hardware driver or a
desktop session. Runs on real desktops follow
[the Linux checklist](../../../scripts/checklists/linux-full-run.md) and are
recorded on issue #500.
