# copilot-pace

One terminal line showing how many GitHub Copilot credits are left this month,
and whether your usage is on pace to last until the monthly reset.

```
Copilot ▕████░░░░░░▏ 4969/13900 · today ≤ 3022 (+1947 ▲) · 470/day for 19 days · → 22857 EOM · 11:20
```

| Part | Meaning |
|---|---|
| `▕████░░░░░░▏ 4969/13900` | credits used / monthly allowance |
| `today ≤ 3022 (+1947 ▲)` | budget by end of today, and how far over (▲) or under (▼) it you are |
| `470/day for 19 days` | credits left per remaining working day (today included) |
| `→ 22857 EOM` | projected usage at end of month; dropped first when the line is too narrow |
| `11:20` | time of the data; `stale 11:20` in loop mode when the latest fetch failed |

Colour: green when on budget, yellow up to 10 % over, red beyond that.

## Requirements

The [GitHub CLI](https://cli.github.com/), logged in with the account that has
the Copilot seat (`gh auth status`; switch with `gh auth switch`). copilot-pace
runs `gh api -i /copilot_internal/user` and never handles tokens itself. The
endpoint is undocumented and may change; missing values are shown as `?`.

## Usage

```
copilot-pace                       # print one line and exit
copilot-pace --every 5             # redraw in place every 5 minutes
copilot-pace --skip 2026-12-24,2026-12-28..2026-12-31
copilot-pace --include-weekends
copilot-pace --allowance 1500      # when the API reports an unlimited quota
```

Weekends and `--skip` dates are not working days: the daily budget does not
grow on them (usage still counts). `--skip` is repeatable; dates from
`COPILOT_PACE_SKIP` (same syntax) are added to it. `NO_COLOR` or `--no-color`
turns colours off; they are also off when stdout isn't a terminal.

Exit codes: `0` success, `1` fetch/parse failure, `2` invalid arguments.

### In a Rex pane

Open a 1-line-high pane and run:

```
export COPILOT_PACE_SKIP=2026-12-24..2026-12-31
copilot-pace --every 5
```

The line is truncated to the pane width, so the pane never scrolls. In loop
mode a failed fetch keeps the last good data with a `stale` marker, and rate
limits (403/429) are honoured via `retry-after`/`x-ratelimit-reset` or
exponential backoff.

## Development

All commands go through [`just`](https://github.com/casey/just): `just setup`
once, then `just check` (fmt, clippy, tests with a 100 % line-coverage gate
excluding `src/main.rs`), `just run`, `just watch`, `just size`. See
[PLAN.md](PLAN.md) for the design.
