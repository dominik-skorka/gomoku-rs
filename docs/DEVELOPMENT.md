# Development

Checks, CI and releases. How work is organized is in [AGENTS.md](../AGENTS.md).

## Checks

Install Rust with [rustup](https://rustup.rs/). The toolchain version is
pinned in `rust-toolchain.toml`; rustup installs it on the first `cargo` call.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
```

## Dependencies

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

## Coverage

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

## Check with the website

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

## Clients

To check that clients generated from the OpenAPI document compile and can use
the server, as CI does:

```bash
tools/clients/check.sh kotlin
tools/clients/check.sh swift
```

The script downloads [OpenAPI Generator](https://openapi-generator.tech/),
generates the client into a temporary directory, compiles it with the small
program in `tools/clients` and lets that play a move on the server of this
checkout, on port 8019 (`PORT` changes it). A second argument names the address
of a server that already runs, without `/v1`, e.g. a website. It needs Java, for Kotlin also
[Gradle](https://gradle.org/), for Swift also [Swift](https://www.swift.org/) 6.

For a client of your own, take the `generate` commands from the script. For
Kotlin, `--name-mappings size=size` keeps the name of the board's `size`.

## Mutation tests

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
tries a whole file (then without `--diff` in the last command).

The script edits this working tree while it runs (and puts every file back), so
commit first and do not edit or build here meanwhile. It makes two passes: the fast tests of the changed crate, then all tests for the
changes that are still unnoticed (up to about 5 minutes for each of them). Some
changes make a loop take memory without end; each process may take 2 GiB, and as
many tests as the machine has cores run at once.

What to do with an unnoticed change (documentation examples are not run, so a
change that only they notice is listed too):

- Usually: add a test that fails with it. `cargo mutants` prints the file, the
  line and the change.
- If the change makes no difference that a test could or should see: add it to
  `exclude_re` in `.cargo/mutants.toml`, with a comment that gives the reason.

## Speed check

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
| `ci.yml` (CI) | Every pull request and every push to `main` | The four commands of [Checks](#checks), required by the `main` ruleset, and `image`, which builds and checks the Docker image (not required). On a pull request `fmt` also checks that only a release changes the version; on `main` `publish-image` then publishes the image and `release` a [release](#releases), skipping every other commit |
| `review.yml` (Blunder review) | Pull requests that change `crates/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, the workflow or `.github/gomoku-ci.toml`; by hand | `gomoku review` of the PR's `threat` against the PR's base (`rev=`), 20 games. FAIL fails the job. The report is in the run's summary, `review.json` in the `review` artifact |
| `match.yml` (Strength match) | Adding the `match` label to a pull request (remove and re-add it to run again); by hand | The same review as a gate, then `gomoku match --fail-if-weaker` of the PR's `threat` against its base, 1000 games (about 15 min). Fails only when the PR is significantly weaker. Reports in the run's summary, JSON files in the `match` artifact |
| `deny.yml` (Dependencies) | Every pull request and every push to `main`; advisories only: every Monday and by hand | `cargo deny check` of the crates in `Cargo.lock` with the rules in `deny.toml` |
| `vulnerabilities.yml` (Vulnerabilities) | Every pull request and every push to `main`; every day; by hand | Known vulnerabilities of the crates in `Cargo.lock`, from OSV and from the crates' authors. The findings and their sources are in the run's summary |
| `coverage.yml` (Coverage) | Pull requests that change Rust code, the parity fixtures or the coverage tools; every push to `main`; by hand | Line coverage per crate and the files with the most uncovered lines, in the run's summary; the HTML report in the `coverage` artifact. No threshold: it fails only when a test fails. The slow parity test files listed in `.config/nextest.toml` are left out |
| `mutants.yml` (Mutation tests) | Pull requests that change `crates/` or the mutation test tools; by hand | The [mutation tests](#mutation-tests) of the changed lines, or by hand of any files, in parallel jobs of at most 45 minutes. A table per file in the run's summary. Red when a change is unnoticed or was not tried |
| `speed.yml` (Speed check) | Pull requests that change the code of `gomoku-core` or `gomoku-brain`, the dependencies, the toolchain or the check; by hand | The [speed check](#speed-check) against the PR's base. The table is in the run's summary. Red when a benchmark needs over 5% more instructions for the same results |
| `clients.yml` (Clients) | Pull requests and pushes to `main` that change `crates/gomoku-api` or `tools/clients`; by hand | The Kotlin and the Swift [client](#clients), each in a job of its own |

`review.yml`, `match.yml`, `deny.yml`, `vulnerabilities.yml`, `coverage.yml`,
`mutants.yml`, `speed.yml` and `clients.yml` are not required checks.

By hand (Actions, Run workflow, on `main` or a branch) `review.yml`, `match.yml` and `speed.yml` take a `base` revision
(default `origin/main`), the first two also a game count.

Built `rev=` engines are cached by base SHA (`actions/cache` of `~/.cache/gomoku-match`, saved also when the review or
match fails). A pull request's cache entry is visible only to that pull
request, and a new base starts from an empty cache (about 20 s to build).

`review.yml` and `match.yml` run the engines with `config=.github/gomoku-ci.toml`, a file
without brain aliases, so `threat` is the brain type with its defaults and
not the repository `gomoku.toml`'s tuned alias, for which the game counts
would be far too slow (#59).

## Releases

[CHANGELOG.md](../CHANGELOG.md) says what changed in each version. CI publishes a
version as a tag and a [GitHub Release](https://github.com/dominik-skorka/gomoku-rs/releases)
when a pull request `chore(release): vX.Y.Z` is merged; no other pull request may
change the version.

CI also publishes the container image of every commit on `main`, once the
other jobs of `ci.yml` have passed, as `ghcr.io/dominik-skorka/gomoku-api-rust:sha-<commit>`. A
release gives that same image its version as a second name.

A release has the file `test-results.zip`: the result of every test, documentation tests
included, as JUnit XML, from the CI run that published it. `tools/test_results/junit.py` makes it
from the output of `cargo test`; every CI run has it as the artifact `test-results`.
Once a version is published, rerun at most the job `release`: a new test run makes another file, and
that job then fails because it is not the published one.
