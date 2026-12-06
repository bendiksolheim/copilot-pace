# copilot-pace — Plan

A small Rust utility that shows, on a single terminal line, how many GitHub Copilot AI credits are left this month and whether usage is on track to last until the monthly reset.

Primary use: a 1-line-high Rex terminal pane running in loop mode (`--every 5`).

## Goals

- One line of output, readable at a glance: credits used/total, budget by end of today, over/under, credits per remaining working day.
- Single run by default; looping only when asked for with `--every <minutes>`.
- Small binary, small memory footprint, ~0 CPU while idle.
- Piggyback on the `gh` CLI for authentication — no tokens handled by this tool.
- 100% test coverage (lines), excluding `main.rs`.
- All developer commands hidden behind `just`.

## Non-goals

- No full-screen TUI, no history graphs, no persistence.
- No sub-day resolution: the budget is calculated per whole day (to 23:59), not per working hour.
- No HTTP client or TLS stack in the binary.
- No organization/admin billing endpoints.

---

## Key decisions

### 1. Data source: shell out to `gh`

Each fetch runs:

```
gh api -i /copilot_internal/user
```

- `gh` handles auth and token refresh; we never see a token.
- No HTTP/TLS dependencies in our binary.
- `-i` includes the status line and response headers, needed for rate-limit handling.
- Cost: one short-lived `gh` process per fetch — negligible at a 5-minute interval.
- **Caveat:** `/copilot_internal/user` is undocumented and may change without notice. The parser must be defensive (see §3).

**Example response:** `copilot_internal_user.json` holds a real example response from the endpoint. It is the reference for field names and units, and is used (sanitized) as the main test fixture in `tests/fixtures/`.

### 2. Run modes, poll interval and rate limits

- **Default: single run.** Fetch once, print one line, exit. Exit code non-zero on fetch/parse failure.
- **Loop: `--every <minutes>`.** Fetch, redraw the line, sleep, repeat. Minimum 1 minute (lower values are rejected with an error). For the Rex pane: `copilot-pace --every 5`.
- Authenticated REST limit: 5,000 requests/hour, shared across all tools acting as the user. A `GET` costs 1 point. `--every 5` is 12 req/h ≈ 0.25% of the budget.
- On `403`/`429` (loop mode):
  - If `retry-after` is present → wait that many seconds.
  - Else if `x-ratelimit-remaining: 0` → wait until `x-ratelimit-reset`.
  - Else → wait at least 60 s, then exponential backoff (cap e.g. 30 min).
  - The wait is never shorter than the `--every` interval.
- Never hammer the API while rate limited.
- On any fetch failure in loop mode, keep showing the last good data with a `stale` marker rather than replacing the line with an error.

### 3. Parsing

- `serde` + `serde_json`, deserializing only the fields we use.
- Field names and structure taken from `copilot_internal_user.json`.
- Every field `Option<…>`; unknown fields ignored.
- Missing values render as `?` instead of failing.
- Use `quota_reset_date` from the response as the period end rather than computing the reset ourselves.

### 4. Pace calculation (core logic)

Resolution is **one day**. The question answered is: *how many credits can I have used by the end of today (23:59) and still be on pace?*

#### Working days

- A day counts as a working day unless it is excluded.
- **Weekends are excluded by default.** `--include-weekends` turns this off.
- **Specific dates are excluded with `--skip`**, which is repeatable and accepts single dates or inclusive ranges:
  ```
  --skip 2026-12-24 --skip 2026-12-25..2026-12-31
  --skip 2026-12-24,2026-12-28..2026-12-31
  ```
- Skip dates can also come from the `COPILOT_PACE_SKIP` environment variable (same syntax), so a Rex pane command line stays short. Flag values and env values are combined.
- Skip dates outside the current billing month are ignored.

#### Definitions

| Symbol | Meaning |
|---|---|
| `A` | Total monthly allowance (from the response, or `--allowance` if the response says unlimited) |
| `W` | Working days in the billing month |
| `D` | Working days from the 1st up to **and including** today |
| `P` | Working days strictly before today (`D − 1` if today is a working day, else `D`) |
| `U` | Credits used |

#### Derived values

- **Budget by end of today:** `B = A × D / W`
- **On track:** `U ≤ B`; delta = `U − B`
- **Remaining per working day** (today included): `(A − U) / (W − P)`
- **Projected end of month:** `U / D × W` (undefined when `D = 0`)

#### Rules and edge cases

- On a non-working day (weekend or skipped), `D` doesn't grow, so the budget stays at the previous working day's level. Usage on those days still counts against `A`.
- `D = 0` (e.g. month starts on a weekend and today is the 1st): budget 0, no projection.
- `W − P = 0` (after the last working day of the month): remaining-per-day shown as `—`.
- `W = 0` (every day excluded): show a clear message, no division.
- The billing month resets at 00:00 UTC on the 1st (01:00 in Oslo). "Today" is the local date; the month boundaries come from `quota_reset_date`.
- Month starting on Saturday/Sunday; leap February; skip ranges crossing the month boundary.

Status colour: green when `U ≤ B`, yellow when `U` is within a small margin above `B` (e.g. ≤ 10%), red beyond that.

### 5. Dates

`jiff` for time-zone–aware local date, weekday and calendar arithmetic. Reads the system tz database. The current time is **always injected** (never read inside logic) so tests are deterministic.

### 6. Output

- One line, truncated to terminal width (falls back to the full line when width is unknown).
- Single run: print the line with a trailing newline.
- Loop mode: redraw in place with `\r\x1b[2K` and no newline, so the 1-line Rex pane never scrolls.
- ANSI colours; `--no-color` and `NO_COLOR` turn them off.

Example:

```
Copilot ▕██████░░░░▏ 612/1500 · today ≤ 600 (+12 ▲) · 68/day for 13 days · 11:20
```

### 7. Footprint

Dependencies: `serde`, `serde_json`, `jiff`, `lexopt` (args). No `tokio`, no `reqwest`, no Ratatui, no `crossterm`.

```toml
[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
strip = true
```

Idle = blocked in `thread::sleep` → no CPU. Target: binary < 1 MB, RSS a few MB. Verify with `just size`; these are targets, not measured numbers.

---

## Architecture (designed for testability)

Everything except `main.rs` is pure or depends on injected traits, so it can be unit-tested without real processes, clocks or terminals.

```
src/
  main.rs      # wiring only: parse args, build real impls, call app::run. Excluded from coverage.
  lib.rs       # module declarations, re-exports
  args.rs      # CLI + env parsing into a Config (pure: takes an iterator of OsString and env values)
  config.rs    # Config type, defaults, validation (--every minimum, --skip date/range parsing)
  fetch.rs     # Runner trait + response splitting (status, headers, body)
  model.rs     # serde structs + conversion to a Usage domain type
  ratelimit.rs # decide next wait from status + headers + attempt count (pure)
  calendar.rs  # working-day rules: weekends, skip dates, counts W/D/P (pure)
  pace.rs      # budget, delta, remaining per day, projection (pure)
  render.rs    # format Usage + Pace into a line string, width-aware (pure)
  app.rs       # single run and loop, generic over Runner, Clock, Sleeper, Write
```

Injected seams:

| Trait | Real impl | Test impl |
|---|---|---|
| `Runner` — run `gh` with args, return stdout/exit code | `std::process::Command` | Canned responses / errors |
| `Clock` — current `jiff::Zoned` | system time | Fixed or stepping time |
| `Sleeper` — sleep for a duration | `thread::sleep` | Records durations, no-op |
| `std::io::Write` — output | stdout | `Vec<u8>` |

The real `Runner` is tiny and lives in its own module; it is covered by integration tests, not left untested.

`app::run` takes a `max_iterations: Option<usize>` (or the `Sleeper` can signal stop) so loop mode is testable without running forever.

---

## Testing strategy

**Requirement: 100% line coverage of everything except `src/main.rs`.** `just check` fails below 100%.

### Priority order

1. **Unit tests first** (`#[cfg(test)] mod tests` in each module). Fast, deterministic, use fakes for every seam.
2. **Integration tests** (`tests/`) only for what unit tests can't reach: the real `Runner` and end-to-end CLI behaviour.
3. **`main.rs` excluded**: kept to the minimum wiring. Any logic that creeps into it gets moved into the library.

### Unit test coverage by module

- `args.rs` / `config.rs`: default single run; `--every` valid, below minimum, non-numeric; `--skip` single date, range, comma list, repeated flag, reversed range, invalid date; `COPILOT_PACE_SKIP` merged with flags; `--include-weekends`; `--allowance`; `--no-color` / `NO_COLOR`.
- `fetch.rs`: splitting `gh api -i` output into status/headers/body; non-zero exit; malformed output; `gh` not found.
- `model.rs`: the `copilot_internal_user.json` fixture; missing fields; unlimited quota; unknown extra fields; invalid JSON.
- `ratelimit.rs`: `retry-after`; remaining = 0 with reset; generic 403/429; backoff growth and cap; never below `--every`; success resets attempts.
- `calendar.rs`: table-driven over fixed months — weekends excluded/included, skip dates and ranges, ranges crossing month boundaries, month starting on Saturday/Sunday, leap February, all days skipped.
- `pace.rs`: `D = 0`, first working day, mid-month, weekend and skipped "today", last working day, after last working day, `W = 0`, over/under/exactly on budget.
- `render.rs`: green/yellow/red thresholds, `?` for missing values, stale marker, width truncation, no colour, single-run vs loop line endings.
- `app.rs`: single run success and failure (exit code); loop with fake sleeper — success, failure keeps last good value with stale marker, rate-limit wait passed to sleeper, stops after `max_iterations`.

### Integration tests (`tests/`)

- `real_runner.rs`: put a fake `gh` script (from `tests/fixtures/bin/`) first on `PATH`; verify the real `Runner` invokes it with the right args and captures output/exit codes.
- `cli.rs`: run the built binary (`env!("CARGO_BIN_EXE_copilot-pace")`) in default single-run mode with the fake `gh` on `PATH` returning `copilot_internal_user.json`; assert on stdout and exit code. Also a failing-`gh` case. This exercises `main.rs` as a smoke test, even though it isn't counted.

### Coverage tooling

- `cargo-llvm-cov` for coverage.
- Exclude `main.rs`: `--ignore-filename-regex 'src/main\.rs'`.
- Gate: `--fail-under-lines 100`.
- Line coverage is the requirement; branch coverage needs nightly and is optional.
- Avoid exclusion attributes except in `main.rs`; if something seems untestable, add a seam instead.

---

## Justfile

All commands go through `just`. Proposed recipes:

```just
default: check

# Build debug
build:
    cargo build

# Build optimized release binary
release:
    cargo build --release

# Single run (pass extra args, e.g. `just run --skip 2026-12-24`)
run *ARGS:
    cargo run -- {{ARGS}}

# Loop mode, every N minutes (default 5)
watch MINUTES="5" *ARGS:
    cargo run --release -- --every {{MINUTES}} {{ARGS}}

# Run all tests
test:
    cargo test

# Coverage summary, fails under 100% (main.rs excluded)
cov:
    cargo llvm-cov --ignore-filename-regex 'src/main\.rs' --fail-under-lines 100

# HTML coverage report
cov-html:
    cargo llvm-cov --ignore-filename-regex 'src/main\.rs' --html --open

# Format code
fmt:
    cargo fmt

# Lint, warnings as errors
lint:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings

# Everything CI should run
check: lint cov

# Release binary size and biggest contributors
size: release
    ls -lh target/release/copilot-pace
    cargo bloat --release -n 15

# Install to ~/.cargo/bin
install:
    cargo install --path .

# Install dev tools
setup:
    cargo install cargo-llvm-cov cargo-bloat
    rustup component add llvm-tools-preview
```

---

## Milestones

1. **Skeleton**: `cargo new`, `Justfile`, release profile, `lib.rs` + empty modules, `just check` green.
2. **Fetch + model**: `Runner` trait, `gh api -i` parsing, serde structs against `copilot_internal_user.json`. Print parsed numbers once.
3. **Calendar + pace**: `calendar.rs` and `pace.rs` with full table-driven tests, including `--skip` and `--include-weekends`.
4. **Render + single run**: `render.rs`, default single-run mode, exit codes.
5. **Loop mode**: `--every`, `ratelimit.rs` backoff, stale marker, in-place redraw; try it in a 1-line Rex pane.
6. **Integration tests**: fake `gh` on `PATH`, CLI smoke tests. Reach 100% coverage.
7. **Polish**: measure with `just size` and RSS; README with the Rex pane setup and `COPILOT_PACE_SKIP` example.

## Decisions made during implementation

- **Skip file:** not added; flag + `COPILOT_PACE_SKIP` are enough.
- **Account:** always the active `gh` account (`gh auth switch` to change it). An account without Copilot renders as `?/?`.
- **Terminal width:** `libc` `TIOCGWINSZ` ioctl on stdout in `main.rs` (re-read every redraw), falling back to `$COLUMNS`, then no truncation. `libc` is the one extra dependency.
- **Projection:** shown as `→ N EOM`, dropped first when the line doesn't fit.
- **Quota:** `quota_snapshots.premium_interactions`; `U = credits_used` (fallback `entitlement − quota_remaining`), `A = entitlement`.
- **Yellow margin:** `B < U ≤ 1.1 × B`.
- **Period:** from `quota_reset_date` (one month back, end = day before reset); calendar month of today if missing.
- **Colours** are also disabled when stdout is not a terminal.
- **Real `Runner`** takes the program path (`GhRunner::with_program`), so `tests/real_runner.rs` points at fake scripts directly; `tests/cli.rs` puts them first on `PATH`.
