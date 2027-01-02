# Command line

The commands of the binary `gomoku` and their settings. To build it, see the
[README](../README.md#quick-start), or run it from a checkout with
`cargo run --release -p gomoku-cli -- <command>`. `gomoku <command> --help` lists
every option.

## Configuration

Settings come from `gomoku.toml`. The CLI takes, in order, `--config PATH`
(`config=PATH` in a `match` or `review` engine), the file named by
`GOMOKU_CONFIG`, or the first `gomoku.toml` in the current directory or a
parent (the search stops at a directory with `.git` or `pyproject.toml`).
Without a file the built-in defaults apply.

The repository's [`gomoku.toml`](../gomoku.toml) holds the game defaults and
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

## Play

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
| `--black SPEC`, `--white SPEC` | `keyboard`, `random` | `NAME[,KEY=VALUE...]`: `keyboard`, a brain (`random`, `minimax`, `negamax`, `alphabeta_basic`, `alphabeta`, `threat`, `tictactoe`) or a `[brains.<alias>]` from `gomoku.toml`; values are TOML values or plain words |
| `--board-size N` | `[game] board_size` (15) | 3-25. The stones in a row that win are `[game] win_length` of `gomoku.toml` (5); `tictactoe` plays three in a row on 3x3, the other brains five in a row, two `keyboard` players any game |
| `--config PATH` | `gomoku.toml` found from the current directory (in the repository: the root [`gomoku.toml`](../gomoku.toml)), or `GOMOKU_CONFIG` | Settings file |
| `--record` / `--no-record` | `[recording] enabled` (off) | Write a JSON recording and its `.md5sum` |
| `--record-dir DIR` | `[recording] directory` (`recordings`) | Where recordings go |
| `--seed N` | fresh randomness | Seeds the players that choose at random, `random` and `tictactoe` (Black `N`, White `N + 1`) |

Type moves as a column letter and a row number, e.g. `H8` or `h8`.

### Brain settings

| Brain | Settings |
|---|---|
| `random` | none; `--seed` repeats a game |
| `minimax`, `negamax` | `depth` (1-10, default 3), `evaluator` (`pattern`, `pattern_open3`), `move_generator` (`radius`), `time_limit_s` |
| `alphabeta_basic` | As `negamax`, without `time_limit_s` |
| `tictactoe` | `strength` (`easy`, `medium`, `hard`; default `hard`); `--seed` repeats a game. Only for `[game] board_size = 3` and `win_length = 3`, and not for `match` and `review` |
| `alphabeta` | Every setting of Python's `AlphaBetaBrainSettings` with Python's ranges (default `depth` 4), including the VCF and PNS settings `vcf_depth`, `qs_vcf_depth`, `selective_pns_nodes`, `vcf_breaker_pns_nodes`, `vcf_breaker_time_s` and `defence_policy` |
| `threat` | Every setting of Python's `ThreatBrainSettings` with its nested tables `threats.own`, `threats.opponent`, `threats.defence`, `threats.forks` and `fallback` |

- A non-empty `opening_book`, also in the `fallback` of `threat`, is an error
  ("not available in the Rust port yet").
- As in Python, `[diagnostics] top_candidates` is recorded as the `alphabeta`
  setting of that name unless the alias sets it.

### Time limits

`time_limit_s` is in seconds, 0 means none. When it runs out, the search stops
and plays the move of the last completed iteration. For `threat` it covers the
whole move, fallback included.

The probes have limits of their own, which count also with `time_limit_s = 0`:
`pns_time_s` of `threat` and `vcf_breaker_time_s` of `alphabeta`.

`defence_search_time_s` of `threat` (0-60 s, default 0, Rust only) lets the
fallback search the replies to the opponent's forced win for that long, and the
reply it prefers is probed first. The repository's `gomoku.toml` sets 1.

### Several threads

`probe_threads` (1-64, default 1) of `threat` and `alphabeta` checks the replies
to the opponent's forced win on several threads. The move is the same and
comes sooner, unless a time limit is reached; `pns_time_s` and
`vcf_breaker_time_s` count too, also with `time_limit_s = 0`.

- Use at most as many threads as the computer has cores: more slow each probe
  down.
- `alphabeta` uses them only with `defence_policy = "baseline"`, so not with the
  repository's `[brains.alphabeta]`.
- The repository's `gomoku.toml` sets 4 for `threat`. In `gomoku match` and
  `gomoku review` with several `--jobs` the games already use the cores, so set
  1 there: `--a threat,probe_threads=1`.

## Match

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
differ from Python's for the same `--seed` ([PARITY.md](PARITY.md)).

A `threat` engine from a revision before #113 (`rev=`) refuses
`defence_search_time_s`: give it the settings file of that revision, e.g.
`git show REV:gomoku.toml > /tmp/old.toml` and `config=/tmp/old.toml`.

## Review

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

## Playback

```bash
gomoku playback recordings/gomoku_20261216_120000.json --from-move 10
```

In a terminal: right arrow next move, left arrow previous, `q` quits. With
stdin from a pipe or file, lines `n`, `p` and `q` do the same:

```bash
printf 'n\nn\nq\n' | gomoku playback recordings/gomoku_20261216_120000.json
```

Python recordings play back as well; recordings written by this binary load
in Python ([PARITY.md](PARITY.md)).
