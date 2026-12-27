# gomoku-rs

A **Gomoku (Five in a Row)** engine in Rust: a port of the Python reference
implementation [`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku).

Part of the [Gomoku project](https://github.com/dominik-skorka/gomoku-deploy): start
there for the map of all repositories and the documentation of the whole.

## About this project

Two goals:

- learning Rust;
- an alternative architecture for the same engine, with move-for-move parity
  as a cross-check: for the same position and settings, the deterministic
  brains of both implementations must choose the same move, so either one can
  catch regressions in the other.

The port proceeds in phases. Phase 1 (MVP, issue
[#1](https://github.com/dominik-skorka/gomoku-rs/issues/1)) covers the core
rules, the simple brains (`random`, `minimax`, `negamax`), a CLI,
documentation and CI. The brains `alphabeta` and `threat` followed, then a
REST API for the existing web frontend (issue
[#75](https://github.com/dominik-skorka/gomoku-rs/issues/75)); `mcts` comes
later.

**Status:** `gomoku-core` has the board, rules, game loop, settings and
recordings; `gomoku-brain` has the `random`, `minimax` and `negamax` brains
with the `pattern` evaluation and the `radius` move generator. Both are
checked against fixtures exported from Python. `alphabeta_basic` (issue
[#12](https://github.com/dominik-skorka/gomoku-rs/issues/12)) is a Rust-only
brain: negamax with plain alpha-beta pruning, checked to choose the same moves
as negamax while searching fewer positions (see
[docs/PARITY.md](docs/PARITY.md)). `alphabeta` (parent issue
[#14](https://github.com/dominik-skorka/gomoku-rs/issues/14)) is the port of
Python's alpha-beta brain, with its root VCF pre-check, selective PNS and
quiescence VCF (issue [#33](https://github.com/dominik-skorka/gomoku-rs/issues/33));
it chooses Python's moves. `threat` (issue
[#32](https://github.com/dominik-skorka/gomoku-rs/issues/32)) looks for
forced wins by threats (VCF, PNS or VCT) for both sides, answers the
opponent's, and otherwise plays `alphabeta`; it chooses Python's moves
too. The `gomoku` binary plays and replays
games in the terminal, and pits engines against each other (`match`) or
checks them for tactical blunders (`review`). [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) maps the
crates and types onto the Python packages.

## Layout

| Crate | Responsibility | Python counterpart |
|---|---|---|
| `crates/gomoku-core` | Board, rules, settings, game recordings | `packages/gomoku` |
| `crates/gomoku-brain` | Brains, evaluation, move generation | `packages/gomoku-brain` |
| `crates/gomoku-cli` | Binary `gomoku` | `packages/gomoku-cli` |
| `crates/gomoku-api` | Binary `gomoku-api`: REST API | `packages/gomoku-fastapi` |

See [ADR 0001](docs/adr/0001-workspace-layout.md) for why the workspace is
split this way.

## Usage

Build and install the binary from a checkout (or run it with
`cargo run --release -p gomoku-cli -- <command>`):

```bash
cargo install --path crates/gomoku-cli --locked
gomoku --help
```

### Configuration

Settings come from `gomoku.toml`. The CLI takes, in order, `--config PATH`
(`config=PATH` in a `match` or `review` engine), the file named by
`GOMOKU_CONFIG`, or the first `gomoku.toml` in the current directory or a
parent (the search stops at a directory with `.git` or `pyproject.toml`).
Without a file the built-in defaults apply.

The repository's [`gomoku.toml`](gomoku.toml) holds the game defaults and
the brain aliases of the Python reference implementation (`minimax`,
`negamax`, `alphabeta`, `threat`; without `alphabeta_depth_6`, and `mcts` is
not ported). An alias shadows the brain type of the same name, so inside the
repository `--black threat` plays the tuned `[brains.threat]` (about
20 times slower per move than the type's defaults). Elsewhere, or with
another `--config`, `threat` is the brain type with its defaults:

```bash
# The tuned threat brain (run inside the repository).
gomoku play --black threat --white alphabeta --board-size 15
# The threat brain type with its built-in defaults.
gomoku play --config .github/gomoku-ci.toml --black threat --white alphabeta
```

### Play

```bash
# You (Black, keyboard) against a random brain (White), 15x15.
gomoku play

# Two brains on 9x9, recorded to ./recordings.
gomoku play --black minimax,depth=2 --white negamax,depth=2 --board-size 9 --record

# Settings changed for one game; an alias from gomoku.toml works the same way.
gomoku play --black keyboard --white negamax,depth=3,evaluator=pattern_open3
gomoku play --black alphabeta_basic,depth=3 --white negamax,depth=3 --board-size 15
gomoku play --black alphabeta,depth=4,lmr=true --white negamax,depth=2

# A time limit per move: the deepest completed iteration within 0.5 s.
gomoku play --black alphabeta,depth=10,time_limit_s=0.5 --white negamax,depth=5,time_limit_s=0.5

# The [brains.alphabeta] alias of gomoku.toml (VCF, selective PNS, breaker
# probes; tuned in Rust) searches 6 plies deep, up to 10 s per move. The
# second line plays with Python's values.
gomoku play --black alphabeta --white threat --board-size 15
gomoku play --black alphabeta,depth=4,qs_vcf_depth=12,time_limit_s=120,defence_policy=baseline --white threat
gomoku play --black alphabeta,vcf_depth=12,qs_vcf_depth=4,defence_policy=adaptive

# The threat brain with the [brains.threat] alias of gomoku.toml (tuned in
# Rust); Python's shipped alias plays as it is too. Dotted keys reach nested tables.
gomoku play --black threat --white alphabeta --board-size 15
gomoku play --black threat,time_limit_s=2,fallback.depth=3,threats.own.split_threes=true

# Random players repeat the same game with the same seed (Rust only).
gomoku play --black random --white random --seed 42
```

| Option | Default | Meaning |
|---|---|---|
| `--black SPEC`, `--white SPEC` | `keyboard`, `random` | `NAME[,KEY=VALUE...]`: `keyboard`, a brain (`random`, `minimax`, `negamax`, `alphabeta_basic`, `alphabeta`, `threat`) or a `[brains.<alias>]` from `gomoku.toml`; values are TOML values or plain words |
| `--board-size N` | `[game] board_size` (15) | 5-25 |
| `--config PATH` | `gomoku.toml` found from the current directory (in the repository: the root [`gomoku.toml`](gomoku.toml)), or `GOMOKU_CONFIG` | Settings file |
| `--record` / `--no-record` | `[recording] enabled` (off) | Write a JSON recording and its `.md5sum` |
| `--record-dir DIR` | `[recording] directory` (`recordings`) | Where recordings go |
| `--seed N` | fresh randomness | Seeds random players (Black `N`, White `N + 1`) |

Type moves as a column letter and a row number, e.g. `H8` or `h8`.
Brain settings: `depth` (1-10, default 3), `evaluator` (`pattern`,
`pattern_open3`), `move_generator` (`radius`). `alphabeta` takes every
setting of Python's `AlphaBetaBrainSettings` (default depth 4) with Python's
ranges, including the VCF and PNS settings (`vcf_depth`, `qs_vcf_depth`,
`selective_pns_nodes`, `vcf_breaker_pns_nodes`, `vcf_breaker_time_s`,
`defence_policy`); a non-empty `opening_book` is an error ("not available
in the Rust port yet").
`minimax`, `negamax` and `alphabeta` have a `time_limit_s` (seconds, 0 = none),
which stops the search when it runs out and plays the move of the last
completed iteration; `alphabeta_basic` has none. `threat` takes every
setting of Python's `ThreatBrainSettings` with its nested tables
(`threats.own`, `threats.opponent`, `threats.defence`, `threats.forks`,
`fallback`); its `time_limit_s` covers the whole move, fallback included;
a fallback `opening_book` is an error. `probe_threads` (1-64, default 1, for
both brains) checks the replies to the opponent's forced win on several
threads: the move is the same, unless a time limit is reached, and comes
sooner. The limits of the probes count too (`pns_time_s` of `threat`,
`vcf_breaker_time_s` of `alphabeta`), also with `time_limit_s = 0`. Use at
most as many threads as the computer has cores: more slow each probe down.
`alphabeta` uses them only with `defence_policy = "baseline"`, so not with the
repository's `[brains.alphabeta]`.
The repository's `gomoku.toml` sets 4 for `threat`. `defence_search_time_s`
of `threat` (0-60 s, default 0, Rust only) lets the fallback search the
replies to the opponent's forced win for that long, and the reply it prefers
is probed first; the repository's `gomoku.toml` sets 1. In `gomoku match` and
`gomoku review` with several `--jobs` the games already use the cores, so
set 1 there: `--a threat,probe_threads=1`. A `threat` engine from a revision
before #113 (`rev=`) refuses `defence_search_time_s`: give it the settings
file of that revision, e.g. `git show REV:gomoku.toml > /tmp/old.toml` and
`config=/tmp/old.toml`. As in Python, `[diagnostics] top_candidates` is
recorded as the `alphabeta` setting of that name unless the alias sets it.

### Match

Two engines play each other over generated openings; every opening is
played twice with colours swapped, and the report gives the score with a
95% interval over opening pairs, the Elo difference and the likelihood that
A is stronger. An engine is a brain (with settings changed as in `play`),
optionally from another git revision (`rev=`, built once and cached in
`~/.cache/gomoku-match`) or with another config file (`config=`):

```bash
# Two settings of one brain, 4 games at a time, all games saved as JSON.
gomoku match --a alphabeta,depth=4 --b alphabeta,depth=3 --games 40 --jobs 4 --out match.json

# The working tree against main; exit 1 if the working tree is significantly weaker.
gomoku match --a brain=threat,rev=main --b threat --games 40 --fail-if-weaker
```

The options, defaults and report are Python's `gomoku match`; the openings
differ from Python's for the same `--seed` ([docs/PARITY.md](docs/PARITY.md)).

### Review

A quick tactical check before a long match: A (the baseline) and B (the
candidate) play a few games as in `match`, and an *oracle*, a proof-number
threat search with its own budget, judges every engine move. It finds five
kinds of blunder: a missed win, a missed block, a losing move (with a move that held), an unsound proof, and a claimed
forced win the game did not bear out. The oracle is an engine without a
brain that answers only these threat-search requests; it runs from A's
revision by default (`--oracle-rev REV`, or `worktree` for the running
binary), and an older revision whose `gomoku engine` still needs `--brain`
is started with `--brain random`, which the threat search does not use; with
`--second-oracle` (default) B's own threat search re-judges each blunder,
and a blunder the two disagree on is DISPUTED. With `--escalate` (default)
each blunder is asked again, unchanged and then with larger settings: one
that a setting fixes is TUNING (the report names the setting and its
think-time cost), one that nothing fixes is a BUG.

```bash
# The working tree against main, 3 games at a time, the review saved as JSON.
gomoku review --a brain=threat,rev=main,probe_threads=1 --b brain=threat,probe_threads=1 \
    --oracle-nodes 1000000 --games 6 --jobs 3 --out review.json

# A quick look on a small board, without retries or boards in the report.
gomoku review --a alphabeta,depth=2 --b alphabeta,depth=3 --board-size 9 --no-escalate --no-boards
```

The oracle must search more than the brains, or it misses their blunders.
Its default of 200,000 nodes is below the 480,000 of `threat` in the
repository's `gomoku.toml`: pass `--oracle-nodes 1000000` for that brain.

The report lists each blunder (B's first) with its retries, its verdict and
the position, then `Verdict: PASS`, `WARN` or `FAIL`. The command exits 1
on FAIL, when B has more BUG blunders than A. The options (games 2-200,
default 6; `--oracle-nodes` 200,000; `--oracle-time` 30 s;
`--escalate-timeout` 300 s; ...), report and JSON file are Python's
`gomoku review`; see `gomoku review --help`.

### Playback

```bash
gomoku playback recordings/gomoku_20261216_120000.json --from-move 10
```

In a terminal: right arrow next move, left arrow previous, `q` quits. With
stdin from a pipe or file, lines `n`, `p` and `q` do the same:

```bash
printf 'n\nn\nq\n' | gomoku playback recordings/gomoku_20261216_120000.json
```

Python recordings play back as well; recordings written by this binary load
in Python ([docs/PARITY.md](docs/PARITY.md)).

### REST API

`gomoku-api` answers move requests over HTTP like Python's `gomoku-api`, on
<http://127.0.0.1:8000> (`--host` and `--port` change it). It reads the same
`gomoku.toml` as `gomoku`, found the same way.

```bash
cargo run --release -p gomoku-api

# In another terminal: White's answer to a stone in the middle of a 5x5 board.
curl -s http://127.0.0.1:8000/v1/move -H 'Content-Type: application/json' -d '{
  "board": {"size": 5, "grid": [
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,1,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0]]},
  "side_to_move": 2,
  "brain": "alphabeta",
  "brain_overrides": {"depth": 4}}'
# {"move":{"row":1,"col":2,"position":"C2"},"brain":"alphabeta","diagnostics":null,"settings":{"depth":4,...},"engine":{"name":"gomoku-rs",...}}
```

| Endpoint | Request | Reply |
|---|---|---|
| `POST /v1/move` | `board` (`size` 5-25, default 15; `grid` of rows with 0 empty, 1 black, 2 white; no grid is an empty board), `side_to_move` (1 or 2), `brain` (a brain type or an alias), optional `brain_overrides` and `diagnostics` | 200 with `move`, `brain` (its type), `diagnostics` (always `null`), `settings` (every setting the move was played with, after `brain_overrides` and the time cap, except those only the server may choose; the `fallback` of a `threat` brain is always complete) and `engine` (as below); 404 for an unknown brain; 422 for an invalid request |
| `GET /v1/brains` | | 200 with `brains`: the brain types, each with `name` and `settings_schema`, the JSON Schema of its settings (limits, defaults, descriptions), from which a client can build a form |
| `GET /v1/brains/{name}/settings` | `name`: a brain type or an alias | 200 with `name`, `type`, `settings` (what a move without `brain_overrides` plays with, `gomoku.toml` and the time cap included) and `engine` (`name` `gomoku-rs`, `version` and `revision`, the commit the server was built from or `unknown`); 404 for an unknown brain; 422 for an invalid alias |
| `POST /v1/brains/{name}/settings` | `name` as above and optional `brain_overrides` | The question whether a move with these settings, for example those of a saved game, is possible; nothing is searched or stored. 200 with the reply of `GET`, where `settings` are those a move would report; 404 for an unknown brain; 422 when a setting is not valid here, with its dotted path in `detail.fields` (only the first one that is unknown or out of range), or for an invalid request or alias |
| `POST /v1/evaluate` | `board` and `side_to_move` as for a move | 200 with `score`, the static score of the position for that side (no search); 422 for an invalid request |
| `GET /v1` and `GET /versions` | | The API version with its path, status and release date; the list of versions |
| `GET /v1/openapi.json` | | The OpenAPI document of these `/v1` endpoints |
| `GET /healthz` | | `{"status": "ok"}` |

A search takes at most `[api] max_time_limit_s` seconds (default 10), whatever
brain and `brain_overrides` a request names. One search runs per CPU core, or as
many as `[api] max_parallel_searches` says. A further request waits for its turn
up to that time limit and one second, so an answer can take about twice the
limit; then the reply is 429 with the error `server_busy` and `Retry-After`.
With `max_time_limit_s = 0` it waits without end. The `probe_threads` of a
request are cut to the server's own value for that brain, which is what the
settings in the reply show. `threat` of the repository's `gomoku.toml` may use 4
threads in each search: with several players at once set its `probe_threads` to
1. Every reply carries `X-Request-ID`, the client's value or a new one, and
every reply under `/v1` `API-Version: v1`, except answers to CORS preflights.
The settings `defence_policy`, `defence_search_time_s`, `top_candidates` and
`opening_book` belong to the server's `gomoku.toml`: no reply shows their values
and no request can change them.

One client address may send 120 requests per minute to each endpoint
(`[api] rate_limit_default`) and ask for 30 moves per minute
(`rate_limit_compute`); beyond that the reply is 429 with the limit and
`Retry-After`. Clients behind a proxy share one address, unless the proxy
sends `X-Forwarded-For` and runs on the same machine as the server or is
listed in `trusted_proxies`, e.g. `["172.16.0.0/12"]`. A client in a listed
network can choose its address and so avoid the limits, if it connects
directly or if the proxy adds to the client's `X-Forwarded-For` instead of
replacing it. Web pages of other origins cannot call the API until `cors_origins` lists them. The
server has no authentication: keep it on the local machine. The differences
from Python's API are listed in [docs/PARITY.md](docs/PARITY.md).

Environment variables override the settings of `[api]`, with the names of
Python's server:

| Variable | Example |
|---|---|
| `GOMOKU_API__MAX_TIME_LIMIT_S` | `5` |
| `GOMOKU_API__MAX_PARALLEL_SEARCHES` | `2` |
| `GOMOKU_API__RATE_LIMIT_DEFAULT` | `240/minute`; empty for no limit |
| `GOMOKU_API__RATE_LIMIT_COMPUTE` | `60/minute`; empty for no limit |
| `GOMOKU_API__CORS_ORIGINS` | `["http://localhost:5173"]` (JSON) |
| `GOMOKU_API__TRUSTED_PROXIES` | `["172.16.0.0/12"]` (JSON) |

The server does not start with an invalid setting and names it, or its
variable.

### Docker

The image contains `gomoku-api` and the repository's `gomoku.toml`, and
serves on port 8000 as a user without rights:

```bash
docker build -t gomoku-api-rust .
docker run --rm -p 127.0.0.1:8000:8000 -e GOMOKU_API__RATE_LIMIT_COMPUTE=60/minute gomoku-api-rust
```

Add `--build-arg REVISION="$(git rev-parse HEAD)"` to the build and the server
names this commit as the `revision` of its `engine`; the image passes it in
the variable `GOMOKU_BUILD_REVISION`. Without it, and for a server started
with `cargo run`, the revision is `unknown`.

For other brain settings mount a file of your own:
`-v "$PWD/my.toml:/etc/gomoku/gomoku.toml:ro"`. Behind a proxy that
intercepts TLS, add its CA certificate to the build:
`--secret id=extra_ca,src=/path/to/ca.pem`. `tools/image/check.sh
gomoku-api-rust` checks a built image, as CI does.

### Play in the browser

The page of the website, [gomoku-web](https://github.com/dominik-skorka/gomoku-web),
plays on `gomoku-api` and on the Python server. The whole site, with both
servers, is run by [gomoku-deploy](https://github.com/dominik-skorka/gomoku-deploy).

To try the page with a server from this repository, you need
[Node.js](https://nodejs.org/) 22.12 or later and
[pnpm](https://pnpm.io/installation):

```bash
# Terminal 1: the server, from this repository
cargo run --release -p gomoku-api -- --port 8001

# Terminal 2: the page, from the directory next to this repository
git clone https://github.com/dominik-skorka/gomoku-web
cd gomoku-web
pnpm install
pnpm dev
```

Then open <http://localhost:5173> and choose an algorithm of the server "Rust"
in the settings of a level (the button "Difficulty levels"). Without the
Python server, levels that stay on its algorithms, as all shipped ones do,
cannot play. For another address of the Rust server start the page with
`API_RUST_TARGET=http://HOST:PORT pnpm dev`.

After a change to the API, check it with the page in a checkout of
gomoku-deploy next to this one:

```bash
export COMPOSE_FILE=compose.yaml:compose.build.yaml
export GOMOKU_RS_CONTEXT=../gomoku-rs
docker compose build
scripts/check_site.sh
scripts/check_contract.sh
scripts/check_play.sh
```

They compare the API with what the page expects and play a game on each level
in a browser. They need Docker, and the last one a browser, installed once
([details](https://github.com/dominik-skorka/gomoku-deploy#take-a-newer-version-of-a-component)).

## Build and test

Install Rust with [rustup](https://rustup.rs/). The toolchain version is
pinned in `rust-toolchain.toml`; rustup installs it on the first `cargo` call.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
```

To check the dependencies against `deny.toml` (vulnerabilities, licences,
duplicate versions, sources) as CI does:

```bash
cargo install --locked cargo-deny@0.22.2
cargo deny --all-features check
```

A daily run of the workflow
[Vulnerabilities](https://github.com/dominik-skorka/gomoku-rs/actions/workflows/vulnerabilities.yml)
also looks for known vulnerabilities in the crates of `Cargo.lock`, in the
database [OSV](https://osv.dev/) and in the advisories that the authors of the
crates publish on GitHub. It fails for every one: take a newer version of the
crate. If there is none, or the fault does not reach this program, `gomoku-deploy`
[says what to do](https://github.com/dominik-skorka/gomoku-deploy/blob/main/docs/DEPLOYMENT.md#when-the-daily-check-finds-a-vulnerability).

To see which lines the tests run, as CI does (7 to 15 minutes on 4 cores,
because the counters slow the searches down):

```bash
rustup component add llvm-tools
cargo install --locked cargo-llvm-cov@0.9.4 cargo-nextest@0.9.154
cargo llvm-cov clean --workspace  # or older runs are counted too
cargo llvm-cov nextest --profile coverage --workspace --locked --no-report
cargo llvm-cov report --failure-mode all --lcov --output-path target/lcov.info
python3 tools/coverage/summary.py target/lcov.info
cargo llvm-cov report --failure-mode all --html --open
```

### Mutation tests

Coverage shows which lines the tests run, not whether a test would notice a
mistake in them. [cargo-mutants](https://mutants.rs) makes small mistakes in the
code, one at a time (`<` becomes `<=`, a function returns a constant), and runs
the tests. A change that no test notices points at a missing test. To try the
lines that a branch changes, as CI does:

```bash
cargo install --locked cargo-mutants@27.1.0 cargo-nextest@0.9.154
rm -rf target/mutants  # the last result
mkdir -p target
git diff origin/main...HEAD > target/changes.diff
python3 tools/mutants/mutants.py run --output target/mutants/0 -- --in-diff target/changes.diff &&
  python3 tools/mutants/mutants.py summary --diff target/mutants
```

After `--` go arguments of `cargo mutants`: `--file crates/gomoku-core/src/rules.rs`
tries a whole file (then without `--diff` in the last command). The script edits this working tree while it runs (and puts
every file back), so commit first and do not edit or build here meanwhile. It
makes two passes: the fast tests of the changed crate, then all tests for the
changes that are still unnoticed (up to about 5 minutes for each of them). Some
changes make a loop take memory without end; each process may take 2 GiB, and as
many tests as the machine has cores run at once.

What to do with an unnoticed change (documentation examples are not run, so a
change that only they notice is listed too):

- Usually: add a test that fails with it. `cargo mutants` prints the file, the
  line and the change.
- If the change makes no difference that a test could or should see: add it to
  `exclude_re` in `.cargo/mutants.toml`, with a comment that gives the reason.

### Speed check

Counts the instructions that two benchmarks execute, at a base and in this
working tree, and compares them. Times vary from run to run; instruction counts
of the same code differ by less than 0.1%. To compare a branch with the commit of
`main` that it starts from (Linux with `valgrind`, about 2 minutes):

```bash
git fetch origin main
git worktree add --detach ../gomoku-rs-base "$(git merge-base origin/main HEAD)"
python3 tools/speed/speed.py ../gomoku-rs-base .
git worktree remove --force ../gomoku-rs-base
```

- **FAIL**: over 5% more instructions for the same results. Make the change
  cheaper, or say in the pull request why the extra work is worth it.
- **Warning**: the results differ, so the searches themselves changed and the
  numbers cannot be compared directly. `gomoku match` shows whether the new
  search is better.
- **Not comparable**: the pull request changes the benchmark program.

What it does not see:

- The limit applies to a whole benchmark. `threat_bench` spends about 83% of its
  instructions in the VCT search and 17% in the proof-number search, so the
  latter alone must get about 30% slower before the check fails.
- `alphabeta_bench` runs whole `alphabeta` decisions with the default settings.
  What they switch off, such as null moves or the proof-number search at the
  root, is not measured.
- Whole decisions of `threat` (its defence search, for example) and the brains
  `minimax`, `negamax` and `alphabeta_basic` are not measured either.

## CI

| Workflow | When | What |
|---|---|---|
| `ci.yml` (CI) | Every pull request and every push to `main` | The first four checks above, required by the `main` ruleset, and `image`, which builds and checks the Docker image (not required). On a pull request `fmt` also checks that only a release changes the version; on `main` `publish-image` then publishes the image and `release` a [release](#releases), skipping every other commit |
| `review.yml` (Blunder review) | Pull requests that change `crates/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, the workflow or `.github/gomoku-ci.toml`; by hand | `gomoku review` of the PR's `threat` against the PR's base (`rev=`), 20 games. FAIL fails the job. The report is in the run's summary, `review.json` in the `review` artifact |
| `match.yml` (Strength match) | Adding the `match` label to a pull request (remove and re-add it to run again); by hand | The same review as a gate, then `gomoku match --fail-if-weaker` of the PR's `threat` against its base, 1000 games (about 15 min). Fails only when the PR is significantly weaker. Reports in the run's summary, JSON files in the `match` artifact |
| `deny.yml` (Dependencies) | Every pull request and every push to `main`; advisories only: every Monday and by hand | `cargo deny check` of the crates in `Cargo.lock` with the rules in `deny.toml` |
| `vulnerabilities.yml` (Vulnerabilities) | Every pull request and every push to `main`; every day; by hand | Known vulnerabilities of the crates in `Cargo.lock`, from OSV and from the crates' authors. The findings and their sources are in the run's summary |
| `coverage.yml` (Coverage) | Pull requests that change Rust code, the parity fixtures or the coverage tools; every push to `main`; by hand | Line coverage per crate and the files with the most uncovered lines, in the run's summary; the HTML report in the `coverage` artifact. No threshold: it fails only when a test fails. The slow parity test files listed in `.config/nextest.toml` are left out |
| `mutants.yml` (Mutation tests) | Pull requests that change `crates/` or the mutation test tools; by hand | The [mutation tests](#mutation-tests) of the changed lines, or by hand of any files, in parallel jobs of at most 45 minutes. A table per file in the run's summary. Red when a change is unnoticed or was not tried |
| `speed.yml` (Speed check) | Pull requests that change the code of `gomoku-core` or `gomoku-brain`, the dependencies, the toolchain or the check; by hand | The [speed check](#speed-check) against the PR's base. The table is in the run's summary. Red when a benchmark needs over 5% more instructions for the same results |

`review.yml`, `match.yml`, `deny.yml`, `vulnerabilities.yml`, `coverage.yml`,
`mutants.yml` and `speed.yml` are not required checks. By hand (Actions, Run workflow, on `main` or
a branch) `review.yml`, `match.yml` and `speed.yml` take a `base` revision
(default `origin/main`), the first two also a game count. Built `rev=` engines are cached by base SHA (`actions/cache` of `~/.cache/gomoku-match`, saved also when the review or
match fails). A pull request's cache entry is visible only to that pull
request, and a new base starts from an empty cache (about 20 s to build).
`review.yml` and `match.yml` run the engines with `config=.github/gomoku-ci.toml`, a file
without brain aliases, so `threat` is the brain type with its defaults and
not the repository `gomoku.toml`'s tuned alias, for which the game counts
would be far too slow (#59).

## Releases

[CHANGELOG.md](CHANGELOG.md) says what changed in each version. CI publishes a
version as a tag and a [GitHub Release](https://github.com/dominik-skorka/gomoku-rs/releases)
when a pull request `chore(release): vX.Y.Z` is merged; no other pull request may
change the version.

CI also publishes the container image of every commit on `main`, once the
other jobs of `ci.yml` have passed, as `ghcr.io/dominik-skorka/gomoku-api-rust:sha-<commit>`. A
release gives that same image its version as a second name.

## Contributing

Work follows [AGENTS.md](AGENTS.md): every change starts from an accepted
issue and lands through a reviewed pull request.

## License

[MIT](LICENSE)

## AI diligence statement

This project is developed with AI assistance. See the
[AI diligence statement of the project](https://github.com/dominik-skorka/gomoku-deploy#ai-diligence-statement).
