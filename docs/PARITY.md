# Parity with the Python implementation

`gomoku-rs` is checked against the Python reference implementation
[`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku) with
golden fixtures: JSON files exported from the Python code and replayed by
Rust tests. The Python code is the specification unless an issue accepts a
difference (AGENTS.md P2).

## Reference commit

| | |
|---|---|
| Repository | <https://github.com/dominik-skorka/gomoku> |
| Commit | `22e8a0fc7a5b7395a33b121e58663cb4d88c2d64` (2026-12-18) |
| Commit of `review.json` | `9581dce2ff48ff6e5b39bf95ea5a1a22096508f5` (2026-12-17) |
| Commit of `search_timeout.json` | `fb376b3e175e6f55f892029420f50f0ee3a9f581` (2026-12-25) |
| Generator | `tools/parity/export_fixtures.py`, `generator_version` 22 |

`review.json` stays at the earlier commit because Python's later changes to
`gomoku review` are not ported (decision 2026-12-22, #81); it joins the other
files when they are. `search_timeout.json` comes from the commit that gave
`minimax` and `negamax` a time limit, without moving the other files (decision
2026-12-25, option A in #146). The commits are also recorded in
`tests/fixtures/parity/manifest.json` (`reference_commit`,
`review_reference_commit` and `search_timeout_reference_commit`); the generator refuses to run against another
commit unless given `--update-reference`. Changing the reference commit or regenerating the
fixtures is its own issue, with every changed expectation explained.

## Fixtures

All in `tests/fixtures/parity/`, never edited by hand.

| File | Content | Rust test |
|---|---|---|
| `rules.json` | Move sequences with Python's `get_game_status` after every move: edge cases (each direction, edges, corners, overlines, a move completing two lines, White winning, one short of a win), a full-board draw, seeded random playouts on several board sizes and win lengths | `crates/gomoku-core/tests/parity_rules.rs` |
| `notation.json` | `Move.position` for every cell of a 25x25 board | `parity_models.rs` |
| `config.json` | `GameConfig` accept/reject verdicts for board_size 0-27, win_length 0-28 | `parity_models.rs` |
| `settings.json` | TOML snippets with the values `GomokuSettings` reads, or the first failing field | `parity_settings.rs` |
| `settings/gomoku.toml` | The Python repository's own config file | `parity_settings.rs` |
| `recordings/` | Games recorded by Python's `GameRecorder` with a fixed clock: a win, a draw (5x5), a partial game; player settings with keys in non-alphabetical order and a float; `.md5sum` files | `parity_recordings.rs` |
| `positions.json` | Positions for the brain fixtures (id, board size, moves; side to move alternates from Black): empty boards, seeded local walks on radius-2 candidates sampled at 1-30 stones (5x5 to 25x25), dense prefixes of rules playouts, nearly full 5x5 boards (1-4 empty cells), crafted overlines of 6 to 12 stones (open, blocked, edge, both diagonals), seeded 5x5 endgames with 3 empty cells, selected so that scoring a full board as a huge loss (`low`) or win (`high`) for the root side would change Python's move | (input of the files below) |
| `candidates.json` | `radius` (distance 2) candidates of every position, in order | `crates/gomoku-brain/tests/parity_candidates.rs` |
| `evaluate.json` | `pattern` and `pattern_open3` scores of every position for Black and White | `parity_evaluate.rs` |
| `brain_settings.json` | Python's verdict (validated values or invalid) on brain settings for minimax, negamax and random: lax integers, booleans, strings, unknown keys and names | `parity_brain_settings.rs` |
| `brains.json` | Move chosen by minimax and negamax: depths 1-2 on every non-full position (`pattern`, plus `pattern_open3` on every third and on the overlines), depth 3 on seven positions, depth 4 on the endgames, whose moves depend on the 0 Python scores a full board below the root | `parity_brains.rs` |
| `brain_games.json` | Whole games minimax vs negamax at depth 2 (9x9 and 15x15, both colour assignments) through Python's `Game` | `parity_games.rs` |
| `brains.json` (negamax cases), `brain_games.json` | `alphabeta_basic` (Rust only, #12) must choose the fixture move of every negamax case with the Rust negamax's score and no more positions searched, and play the negamax side of every game move for move | `parity_alphabeta_basic.rs`, gomoku-cli `tests/play.rs` |
| `ordering.json` | The `alphabeta` ordering helpers on every position, for the side to move and the opponent, on the radius-2 candidates followed by the last two moves played (occupied cells, which the kernels treat differently): winning candidates (`_check_win`), `_count_open_threes_at`, `_split_threats` with and without forks, `_is_four_threat_move`, `_makes_four_threat_move`, `_is_three_threat_move`, `_own_four_moves`, `AlphaBetaBrain._find_urgent_move`, and `compute_priors` as `f64` bit patterns (#16) | `parity_ordering.rs`, on a `Board` and on a `SearchState` |
| `symmetry.json` | `_board_symmetry_group` and `deduplicate_by_symmetry` (radius-2 candidates and all empty cells) on 20 crafted symmetric positions and every position with at most 8 stones | `parity_ordering.rs` |
| `opening.json` | `lookup_opening_book` on the 3 book positions under all 8 symmetries, near misses (other size, colours, an extra stone, an occupied answer) and every position with at most 4 stones | `parity_ordering.rs` |
| `quiescence.json` | `quiesce` (JIT on, `qs_vcf_depth = 0`) on every position that is not full, for both sides to move: `_find_winning_move`, the stand-pat score, and one call per `qs_depth` 0-4 and window (open, around the stand-pat score, null windows, near the win score; `null` is an infinite bound), plus `forced_left` 0-2 where the side to move must block; `pattern` evaluator, `pattern_open3` on every third position (#17). Scores are asserted; node counts are only printed on a mismatch (decision 2026-12-16) | `parity_quiescence.rs` |
| `alphabeta.json` | Move chosen by `alphabeta` (JIT on, `time_limit_s = 0`, `vcf_depth = qs_vcf_depth = 0`; rows hold the settings that differ from the defaults): defaults at depths 1-4 and 15 option settings at depth 4 (threat ordering off, threat extensions 2, null move with reductions 1, 2 and 4, LMR with default and low thresholds, `eval_ordering_depth` 1 and 5, caps 5, futility margins 200, `early_game_radius` 2, `early_game_threshold` 2 and 15, `pattern_open3`) on every position that is not full; depths 5 and 6 and all options on together at depth 5 on the depth-3 subset and the endgames; 4,010 cases (#18). Only the move is asserted; every fifth case is also searched twice for determinism | `parity_alphabeta.rs` (four parts, run in parallel) |
| `alphabeta_settings.json` | Python's verdict on 147 `alphabeta` settings tables: every integer field at its bounds and just outside, the float fields (`time_limit_s`, `vcf_breaker_time_s`) with lax forms, `nan` and `inf`, lax integers and booleans, `defence_policy`, `opening_book`, strategy names, an unknown key, combinations, and Python's two shipped aliases from `gomoku.toml`. Each row holds `model_dump()` or the error fields (#19) | `parity_alphabeta_settings.rs`: the same settings, or a "not available" error on the first not-ported field Python accepted, or an error on one of Python's error fields |
| `alphabeta_games.json` | Whole games through Python's `Game` on 9x9 and 15x15: `alphabeta` (depth 2 and 3) against `negamax` (depth 2) in both colours and `alphabeta` against itself at depth 3, with each player's `model_dump()` (#19) | `parity_alphabeta_games.rs`; gomoku-cli `tests/play.rs` replays them through `gomoku play` and compares the recorded settings and their field order |
| `alphabeta_timeout.json` | `alphabeta` with `time_limit_s` on a counting clock: the generator replaces `time.monotonic` in `gomoku_brain.alphabeta` (Python's code is unchanged) by a clock whose n-th read returns `n * 2^-12` s, so a budget of `ticks * 2^-12` s runs out on a fixed read. Depth 4 (defaults) and depth 5 (all options on) on the depth-3 subset and the endgames, each with 19 budgets from 1 to 20,000 reads: timeouts before the search, in every iteration, and completed searches; 494 cases. Each row holds the move, `node_count` and the number of clock reads (#20) | `parity_alphabeta_timeout.rs`: `search_with_clock` with the same counting clock gives the same move, nodes and clock reads, so the budget is checked at Python's places |
| `search_timeout.json` | `minimax` and `negamax` at depth 3 with `time_limit_s` on the counting clock of `alphabeta_timeout.json`, on the depth-3 subset and the endgames, each with 10 budgets from 1 to 1,500 reads; 260 cases with the move and the number of clock reads. `schemas`: the settings schemas of both brains as `GET /v1/brains` sends them, as text for the order of the keys (#146) | `parity_search_timeout.rs`: `choose_with_clock` and `search_with_clock` on the same clock give the same move and clock reads. `crates/gomoku-api/tests/parity_brains.rs`: the schemas |
| `threats.json` | The threat scans (JIT on) on a `SearchState` of every position that is not full, plus every proper prefix of the `alphabeta_games.json` games (523 positions): for both stones and `split` off and on, `_find_four_threats` and `_find_three_threats` (in order), `_has_any_four_threat`, `_has_unblockable_four`, `_count_distinct_three_cells` with caps 0, 1, 2, 3 and 99, `find_fork_cells` (in walk order), and `probe_immediate`; every third position also fork cells after 1-3 extra moves made on the state, every seventh `_line_cells` for each candidate, direction and stone; and, under `threat_spaces`, `ThreatSpace`'s field names in order, its defaults and the two constants (#28) | `parity_threats.rs`, on a `Board` and on a `SearchState`; fork cells after extra moves are compared as sets (see the differences below) |
| `threat_search.json` | VCF and VCT (JIT on) on a `SearchState` of the 523 `threats.json` positions, in 8 threat spaces (`spaces` holds their fields): `_vcf` for both attackers at depths 2, 4, 8 and 20 in the default, runs-only and no-block-fours spaces; `_vct` at depths 4 and 6 on every position, 8 on every third, 12 on every eighth (default space), and at depth 4 in the other seven spaces on every second; on every fourth position a sequence of searches sharing one cache; `_vct_defence_moves_state` for each three of both sides in the default, no-counter-fours and no-block-threes spaces on every fifth; `classify_vcf_breakers` on the radius-2 candidates wherever the opponent has a VCF at depth 20 (default and no-counter-fours spaces); and on every sixth position VCF, VCT and the breakers on a counting clock (as in `alphabeta_timeout.json`) with budgets of 1, 2, 3 and 5 reads, half and one less than the full run's reads: the result or the timeout (with the breaker confirmed so far) and the number of reads (#29) | `parity_threat_search.rs`: the same results in the same order, the same clock reads and timeout points, the state restored after every call |
| `pns.json` | Proof-number search (JIT on) on a `SearchState` of the 523 `threats.json` positions, in 7 threat spaces (`spaces` holds their fields): `pns_threat_status` for both attackers with `max_nodes` 1, 2, 10, 100 and 1,000 in the default space, 10,000 on every second position, and 1,000 in the other six spaces on every second position; `check_root_counterattacks` with `vcf_depth` 20 and 6 wherever the opponent has a VCF; `_attack_cells` and `_pns_defence_cells` in four spaces and `_unblockable_four_defences` with split fours on and off on every third position; and on every sixth position, on a counting clock, a far deadline, parent budgets of 1, 2, 3 and 5 reads, half and one less than the full run's reads, and `max_time_s` of 1, 3 and half the full run's reads (testing `child`): status, move and clock reads (#30) | `parity_pns.rs`: the same status and move, cells in the same order, the same clock reads, the state restored after every call |
| `defence.json` | Defence probes (JIT on) on a `SearchState` of the 128 `threats.json` positions where the opponent of the side to move has a VCF at depth 20, with the radius-2 candidates and their `classify_vcf_breakers` result: `_scored_moves` of the candidates, and on a counting clock with a far deadline and budgets of 1 read, a quarter, half and three quarters of the scoring's reads, and one read per candidate (the best move scored before the timeout); `probe_in_order` over the scored candidates with the `threat` brain's probe shape (the opponent's VCF at depth 20, a checkpoint, then its PNS with 1,000 nodes and `max_time_s = stage.remaining()`) with a far deadline and 1, a quarter, half and three quarters of its reads; and on the 71 positions with more than one breaker `compare_breakers` with every policy (1,000 and 10,000 nodes, and 1,000 with counter-attacks, for `adaptive` and `constrained`; 1,000 for `fixed`, which ignores `nodes`, and for `baseline`) with a far deadline, then 1,000 nodes at 1, 2, a quarter and half of its reads, with a fixed `rank` (the last move) whose calls are recorded; 3,305 cases (#31) | `parity_defence.rs`: the same scores and order, the same probe results, choices and `rank` calls, the same clock reads, the state restored after every call |
| `alphabeta_defence.json` | `alphabeta` (JIT on) on the 128 `defence.json` positions with a root list (the VCF breakers where there are several, else the first 8 radius-2 candidates) and the list reversed: `search_defence` at depths 2, 3 and 4, at depth 4 with every option on, and at depth 3 with the candidate caps at 5 (below the lists, so the uncapped root is tested), with an unlimited budget; and at depth 3 on a counting clock, `search_defence` and `choose_move(parent_budget=...)` with `time_limit_s` 0 and half the far run's reads, at a far deadline and at 1, 2, a quarter, half and three quarters of its reads: the move or `"timeout"`, `node_count` (`choose_move`) and the clock reads; 4,311 cases (#39) | `parity_alphabeta_defence.rs`: `search_defence` and `search_on_budget` give the same moves, timeouts and clock reads, and the same nodes when a move is found (Rust's timeout error carries none) |
| `threat_settings.json` | Python's verdict on 72 `threat` settings tables (bounds, lax forms, nested `threats` tables, the `fallback` with and without `depth`, `probe_threads`, fallback settings not ported, the shipped `[brains.threat]` alias): `model_dump()` or the error fields as dotted paths (#32) | `parity_threat_settings.rs`: the registry accepts with the same settings, rejects on one of Python's fields, or gives `NOT_PORTED` for the fallback's file `opening_book` |
| `threat.json` | `threat` moves (JIT on) for the side to move, each on a fresh counting clock (the generator replaces `time.monotonic` in `gomoku_brain.threat` and `gomoku_brain.alphabeta`; the PNS stages read it also without a time limit): the `threats.json` positions with the defaults and with `forks_constrained` (the opponent's VCF and PNS off, split forks, `constrained`, so the fork step and its ranking are reached), every 4th with `vct` and the shipped alias, every 8th with two other threat spaces; the 128 `defence.json` positions with the defaults and the `fixed`, `adaptive` and `constrained` policies. Brains are built like `resolve_brain` builds an alias (from the table's full `model_dump()`); each result holds the plan, the move and the clock reads; 1,952 cases (#32) | `parity_threat.rs` (5 parallel parts): `choose_with_clock` gives the same move and clock reads |
| `threat_timeout.json` | `threat` with `time_limit_s` on the counting clock: every 8th `threats.json` position with the defaults and `forks_constrained`, every 16th also with the alias; limits of 1, 2, a quarter, half, three quarters, one and two times the reads of the run without a limit, so timeouts fall in every step and in the fallback; 913 cases (#32) | `parity_threat_timeout.rs`: the same move and clock reads |
| `threat_games.json` | Whole games through Python's `Game` (win length 5): `threat` (defaults) against `alphabeta` and `negamax` at depth 2 in both colours on 9x9 and 15x15, on one counting clock per game: moves, result, both players' settings and the clock reads (#32) | `parity_threat_games.rs`: the same moves, result and reads |
| `alphabeta_vcf.json` | `alphabeta` moves with Python's VCF and PNS features (JIT on) for the side to move, each on a fresh counting clock in `gomoku_brain.alphabeta` (the root stages read it also without a time limit; `plans` holds the settings): the `threats.json` positions with the root VCF pre-check at depth 2, with breaker probes (10,000 nodes) at depth 3 and the selective PNS at depth 3; every 2nd also with VCF at depth 4 and `qs_vcf_depth` 6 at depth 3, every 4th with `qs_vcf_depth` 12 at depth 4 and the shipped `[brains.alphabeta]` alias, every 8th with `[brains.alphabeta_depth_6]`; the 128 `defence.json` positions with breaker probes at depth 2 and every defence policy; and every position again with the selective PNS for the side *not* to move (the row's `side`), where it proves attacks on the counting clock. Brains are built from the table's full `model_dump()`; each result holds the plan, the move and the clock reads; 3,456 cases (#33) | `parity_alphabeta_vcf.rs` (5 parallel parts): `search_with_clock` gives the same move and clock reads |
| `alphabeta_vcf_timeout.json` | The same features with `time_limit_s` on a counting clock: every 8th `threats.json` position with breaker probes and with the selective PNS at depth 3, every 16th with the shipped alias at depth 3. For each, the run with 600 s takes *R* reads; the limits are 1, 2, *R*/4, *R*/2, 3*R*/4, *R* and 2*R* reads. Each case holds the plan, the limit, the move, `node_count` (`null` when a root stage decided the move: Python's counter then holds only the last `search_defence`'s nodes, as that resets it; the generator learns this by wrapping `root_vcf` and `selective_pns` in `gomoku_brain.alphabeta`) and the clock reads. Then the `defence.json` positions at depth 1 with VCF, with three limits inside the root's breaker scoring (the generator learns its clock reads by wrapping `gomoku_brain.alphabeta_root._scored_moves`), so the scoring times out; 1,161 cases, 257 decided at the root, 92 in the scoring (#33) | `parity_alphabeta_vcf_timeout.rs`: the same move and clock reads, and the same nodes when the main search chose the move |
| `alphabeta_vcf_games.json` | Whole games through Python's `Game` (win length 5): the shipped `[brains.alphabeta]` alias against `negamax` (depth 2) in both colours and against `threat` (defaults), and `[brains.alphabeta_depth_6]` against `threat`, on 9x9 and 15x15, one counting clock per game shared by both brains: moves, result, both players' settings and the clock reads (#33) | `parity_alphabeta_vcf_games.rs`: the same moves, result and reads |
| `match_summary.json` | `gomoku match` statistics: 30 synthetic matches (named outcome sets such as no games, one pair, all draws, whitewashes, plus 16 seeded random ones) built from Python's `GameRecord` with random moves, think times rounded to 0-6 decimals and some illegal-move reasons, under three pairs of engine specs (plain, `rev=` with overrides, `config=` with nested overrides): each case holds the specs and their `label`, `summarize` as `asdict`, `format_summary`'s text and the file `save_records` writes; the records are that file's `games` (#45) | gomoku-cli `match_cmd::report` unit test: the same counts and floats bit for bit, the same report and the same file byte for byte (the workspace uses `serde_json` with its feature `float_roundtrip`, so fixture values and engine think times are read exactly, as Python reads them) |
| `decision_paths.json` | `alphabeta` and `threat` moves with Python's diagnostics on and their `decision_path`: the `threat.json` cases (every 2nd, and every `vct` case), all `threat_timeout.json` cases, the `alphabeta_vcf.json` cases (every 2nd) and all `alphabeta_vcf_timeout.json` cases, each run again with a `MoveDiagnostics` record active (as `match_worker.py` does) on a counting clock that does not count the three reads Python's diagnostics alone make (`alphabeta.py:358`, `alphabeta.py:364`, `threat.py:152`; the generator checks those source lines first). The generator asserts that every such run gives the fixture's move and clock reads, so the path is the plain run's, and that each brain shows every path of its table (`PATH_COVERAGE`). Plus `minimax` and `negamax` at depth 2 on every 16th `positions.json` position (`null`). Each result holds the brain, the plan, the limit in reads (or `null`), the move and the path (or `null`); 4,806 cases (#46) | `parity_decision_paths.rs` (5 parallel parts): `search_with_clock` (`SearchOutcome::path`) and `ThreatBrain::decide_with_clock` give the same move and path on the plain counting clock; every path of the table occurs; `random`, `alphabeta_basic`, `minimax` and `negamax` report none |
| `review.json` | `gomoku review` on recorded answers: Python's `review_game`, `format_report` (with and without boards), `game_line`, `tally`, `verdict` and `save_review`. The oracle and the engines are logged: every request (as compact JSON text, in Python's key order) with its reply, or `null` when the engine failed or timed out. Two kinds of case: the scenarios of Python's `test_review.py` plus escalation, second-oracle and verdict variants, with scripted oracle tables and engines (33 cases); and 12 games played in process by Python brains (`threat` with and without `vct`, `alphabeta`, `negamax`, `minimax`; 9x9 and 15x15; one case without escalation) on the counting clock (think time = clock reads), judged by a node-bound oracle (3,000 nodes, 600 s), one case per opening pair (6 cases). The generator plays those games twice and requires identical output, and asserts that every blunder kind, classification and verdict line occurs. Plus `escalations` for the default settings of every brain type and for hand-written tables (`escalations`) (#47) | gomoku-cli `review::parity` unit test: Rust asks exactly Python's requests in Python's order and gives the same statuses, blunders (`asdict`), progress lines, reports and `--out` file byte for byte; `escalations` gives the same variants and override text |
| `api_move.json` | `POST /v1/move` of Python's REST API through FastAPI's test client, with the `gomoku.toml` in `config` (no rate limits, a time cap that no search reaches): moves of `negamax`, `minimax`, `alphabeta`, `threat` and two aliases with overrides on every 6th `positions.json` position that is not full; about 20 JSON values in each field and in a cell, a row, the grid and `depth`; board sizes in lax and invalid forms; several errors at once; unknown brains, broken aliases, and overrides (unknown, out of range, `null`, `type`, nested tables, and the settings only the server may choose, `defence_policy`, `top_candidates` and `opening_book`, changed and repeated at both levels); bodies that are empty, not JSON or sent with another content type; 372 cases. Each holds the request (`body`, or `raw` text with its `content_type`), the status and the reply without message texts: of a validation error only `type` and `loc` are kept, and `null` stands for Python's plain-text 500 (#76) | `crates/gomoku-api/tests/parity_move.rs`: the same status, move and problems of a request through the router, except for the differences below. `diagnostics` is taken out of the requests, and the cases about it are left out, because this API has no such field (#163) |
| `api_brains.json` | `GET /v1/brains` and `GET /v1/brains/{name}/settings` of Python's REST API with the `gomoku.toml` in `config`, once for each time cap of 0, 0.05 and 10 s: every brain type, aliases with and without a `fallback` table, three broken aliases and two unknown names; 60 cases with the status and the body as `text`, because the fixture file sorts keys and the order of the settings counts (#77) | `crates/gomoku-api/tests/parity_brains.rs`: the same status and problems, and of a success the same body, key order included, except for `mcts`, the text of `probe_threads`, `engine`, which only Rust sends, and `time_limit_s` of `minimax` and `negamax`, which is younger than the file and which the test adds from `search_timeout.json`. `crates/gomoku-brain/tests/settings_schema.rs` (no fixture): the parser accepts every default and limit of the schemas and refuses the values just outside |
| `api_service.json` | Python's REST API with small rate limits, with and without `cors_origins`: 26 series of requests to a new server each, with status, body and the headers for versions, limits and CORS; `POST /v1/evaluate` for both sides of every fourth position of `positions.json`, and invalid requests; the OpenAPI document. `limit_texts`: how Python reads 34 rate limits (#78) | `crates/gomoku-api/tests/parity_service.rs`: the same replies and the same problems, except for the differences below; the OpenAPI document has exactly the endpoints of Python's that are served. Unit test in `rate_limit.rs` for `limit_texts` |
| `manifest.json` | Reference commit, generator version, playout seeds | (generator) |

Rust must also re-serialize every fixture recording byte for byte; that is
stronger than the compatibility goal (either side loads the other's files)
and catches format drift early. Player settings keep their key order
(`serde_json` with `preserve_order`), as Python writes them in field order.

Before writing `candidates.json` and `evaluate.json`, the generator checks
that Python's default (Numba JIT) candidates and evaluation agree with its
pure-Python fallback on every position; the Rust code ports the fallback.
The brains use the default JIT path, as `gomoku play` does.

The `alphabeta` helpers (`ordering.json`) and the threat scans
(`threats.json`) are exported with JIT on and the
Rust code ports the JIT kernels, which differ from Python's pure-Python
fallbacks in places (the generator refuses to run without JIT):

- `compute_priors_grid` scores 5 neighbours as 100,000; the fallback table
  has no row for 5 and scores them 0.
- `find_winning_move_grid`, `find_four_threats_grid` and
  `find_three_threats_grid` skip occupied candidates; `is_four_threat` and
  `compute_priors_grid` score an occupied cell like an empty one.

Priors are compared bit for bit: Rust repeats the kernel's `f64`
operations in the same order, and the fixture stores the bit patterns
because `serde_json` does not guarantee correctly rounded float parsing.

Python's searches check wins with `check_winner`'s default length 5,
whatever the game's `win_length`; Rust does the same (it is Python's
behaviour, not a difference).

The generator refuses to run if the Python checkout is not at the pinned
commit or has uncommitted changes (both checks skipped only with
`--update-reference`, in a regeneration issue).

## Regenerating the fixtures

Needs a checkout of the Python repository with its environment (`uv sync`):

```bash
# everything except review.json and search_timeout.json
git -C ../gomoku checkout 22e8a0fc7a5b7395a33b121e58663cb4d88c2d64
(cd ../gomoku && uv sync --all-packages --frozen)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku \
  python -I tools/parity/export_fixtures.py
# review.json
git -C ../gomoku checkout 9581dce2ff48ff6e5b39bf95ea5a1a22096508f5
(cd ../gomoku && uv sync --all-packages --frozen)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku \
  python -I tools/parity/export_fixtures.py --only-review
# search_timeout.json (half a minute)
git -C ../gomoku checkout fb376b3e175e6f55f892029420f50f0ee3a9f581
(cd ../gomoku && uv sync --all-packages --frozen)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku \
  python -I tools/parity/export_fixtures.py --only-search-timeout
git diff --exit-code tests/fixtures/parity
```

At the reference commits the last command prints nothing: the generator is
deterministic. With `--only-api` it writes only `api_move.json`,
`api_brains.json`, `api_service.json` and the manifest, in about half a
minute. The whole export
takes about 50 minutes, mostly the depth-3 minimax and negamax searches and
the `alphabeta` and `threat` cases. The `review` games use
Python's built-in settings: the generator ignores this repository's
`gomoku.toml` and any `GOMOKU_*` variable.

The brain parity tests search a few hundred positions; the workspace builds
tests with `opt-level = 2` (`[profile.test]` in `Cargo.toml`) so that
`cargo test` takes about a minute instead of more than ten. The
`alphabeta` parity test is split into four test functions, which the test
harness runs in parallel (about 45 s with four cores).

## Rust-to-Python recording round trip

Not run in CI (CI has no Python). Run it when the recording code changes:

```bash
rm -rf /tmp/gomoku-rs-roundtrip
cargo run -p gomoku-core --example record_scripted_game -- /tmp/gomoku-rs-roundtrip
(cd /tmp/gomoku-rs-roundtrip && md5sum -c ./*.md5sum)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku python -I -c "
import pathlib
from gomoku.recorder import load_record
path = next(pathlib.Path('/tmp/gomoku-rs-roundtrip').glob('*.json'))
record = load_record(path)
print(path.name, len(record.moves), 'moves, winner', record.result.winner)
"
```

### Through the CLI

The same check for a game played by `gomoku play`. The moves equal the first
game of `brain_games.json`, which `crates/gomoku-cli/tests/play.rs` also
asserts:

```bash
rm -rf /tmp/gomoku-rs-cli-roundtrip
cargo run --release -p gomoku-cli -- play --black minimax,depth=2 --white negamax,depth=2 \
  --board-size 9 --record --record-dir /tmp/gomoku-rs-cli-roundtrip
(cd /tmp/gomoku-rs-cli-roundtrip && md5sum -c ./*.md5sum)
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku python -I -c "
import pathlib
from gomoku.recorder import load_record
path = next(pathlib.Path('/tmp/gomoku-rs-cli-roundtrip').glob('*.json'))
record = load_record(path)
print(path.name, len(record.moves), 'moves, winner', record.result.winner)
print([(p.provider, p.settings) for p in record.players])
"
```

Expected: `OK`, `17 moves, winner Black` and both players with
`{'depth': 2, 'evaluator': 'pattern', 'move_generator': 'radius'}`. The
terminal output of `play` equals Python's line for line, except for the
Logfire span lines Python prints:

```bash
cargo run --release -p gomoku-cli -- play --black minimax,depth=2 --white negamax,depth=2 \
  --board-size 9 --no-record > /tmp/rs-play.txt
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku gomoku play --black minimax,depth=2 \
  --white negamax,depth=2 --board-size 9 --no-record 2>/dev/null \
  | grep -Ev '^[0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{3} ' > /tmp/py-play.txt
diff /tmp/py-play.txt /tmp/rs-play.txt && echo identical
```

## Known, accepted differences

| Area | Python | Rust |
|---|---|---|
| `Board.place_stone` on an occupied or off-board cell, or with `EMPTY` | Not checked (callers check) | Returns `MoveError` |
| `check_winner` with an off-board last move | `IndexError` | `None` |
| Lax coercion in `gomoku.toml` | All of pydantic's lax mode | Integers as TOML integers, integral floats up to 10^15, or strings `[+-]?digits(_digits)*(.0+)?` after trimming (`"9"`, `"+9"`, `"1_0.0"`); booleans as `true`, `0`/`1`, `0.0`/`1.0` and pydantic's words (`yes`, `off`, ...); pinned in `settings.json`. Anything else is rejected, which may reject a rare value Python accepts |
| Recording fields Python accepts but never writes | Naive or Unix-integer timestamps, string-typed numbers | Rejected (Rust reads everything Python writes) |
| Integers above 2^64 in player settings | Exact | Read and written back as float, e.g. `1e+20` (no brain setting is that large) |
| Wall clock stepping back between moves | Negative `think_time_ms` fails validation, `record_move` raises | `think_time_ms` written as 0 |
| `[evaluation]`, `[bitboard]`, `[diagnostics]`, `[api]` | Validated | Accepted without validation (they switch between Python implementations with equal results, or configure later phases), except `[diagnostics] top_candidates` (1-50), which the CLI passes to `alphabeta` as Python's does, and of `[api]` `max_time_limit_s` (0-600, #76), `max_parallel_searches` (#146), `max_searches_per_client` (Rust only, #164), `cors_origins`, the two rate limits (#78) and `trusted_proxies` (Rust only, #94), which `gomoku-api` uses |
| `[brains.<alias>]` of type `threat`, `mcts` | Resolved | Error "not available in the Rust port yet" when used; the file still loads |
| `alphabeta` settings of features not ported yet: a non-empty `opening_book` | Accepted and used | An error `brains.<alias>.<field>: not available in the Rust port yet` (decision 2026-12-17, option A in #19), checked after the command-line overrides. The VCF and PNS settings (`vcf_depth`, `qs_vcf_depth`, `selective_pns_nodes`, `vcf_breaker_pns_nodes`, `vcf_breaker_time_s`, `defence_policy`) are ported (#33), so Python's shipped aliases play as they are; `probe_threads` above 1 is ported (#68) |
| `alphabeta` `node_count` after a move decided at the root (`root_vcf`, `selective_pns`) | 0, or the node count of the last `search_defence` that `compare_breakers` ran (it resets the brain's counter) | `SearchOutcome.nodes` is 0: it counts only the main search (decision 2026-12-18, option A in #33); the fixtures leave these node counts out |
| `alphabeta` with `time_limit_s > 0` on a real clock | Depth reached in the time | Rust searches about 5 times faster, so in the same time it completes deeper iterations and may choose another move: by design, not a parity value (#20). Parity is checked on a counting clock (`alphabeta_timeout.json`); on the real clock, tests check a legal move within the limit plus 0.25 s. The same holds with `time_limit_s = 0` when the root stages are on (`vcf_depth > 0`): the breaker probes and comparison (`vcf_breaker_time_s`) and the selective PNS (at most 5 s) run on stages of the real clock, so `gomoku play` may choose other moves than Python; the fixtures run them on the counting clock (#33) |
| `minimax`, `negamax` with `time_limit_s > 0` on a real clock | Depth reached in the time | Rust is faster, so it may finish a greater depth and choose another move, as for `alphabeta` above. Parity is checked on a counting clock (`search_timeout.json`, #146) |
| Brain type `alphabeta_basic` | Unknown | Rust only (decision 2026-12-16, #12): plain alpha-beta, checked against negamax (and so transitively against Python's negamax), not against Python's `alphabeta`. Python loads its recordings; it cannot replay the game with that brain |
| Brain type `tictactoe` | Unknown | Rust only (decision 2027-01-02, #179): tic-tac-toe at three levels, also in `GET /v1/brains` and in `available` of an unknown brain |
| Zobrist keys (`zobrist.py`) | `random.Random(0x60_0C0E_2026)` | Rust's own compile-time SplitMix64 table (decision 2026-12-16, #15, ADR 0006): hashes differ, TT rules are the same; moves can differ only on a 64-bit hash collision |
| `_own_four_moves` | A set of cells | `own_four_moves` returns the cells in candidate order (only membership is used) |
| `find_fork_cells` order after moves made on a `SearchState` | Stones walked in the order placed (row-major seed, then moves) | Stones walked row-major on every board (decision 2026-12-17, #28, option B: the more idiomatic choice where only an internal order is at stake). The same cells; their order differs only after moves made on a state. The `threat` brain calls it on a fresh root state, so its moves are not affected |
| `line_cells` with a cell off the board, or a step that is not a unit direction | Not checked: counts the neighbours that are on the board; a `(0, 0)` step loops forever on a stone | `(0, 0, [])` (every Python caller passes a cell on the board and one of the 4 directions) |
| `probe_immediate` | Returns `(move, "instant_win" \| "instant_block")` or `(None, None)`; `Stone.EMPTY` raises | `Option<Immediate>` with `Win(move)` or `Block(move)`; `Stone::Empty` gives `None` |
| Scan context of the threat searches (`_ScanContext`, candidates memoised per ply) | Passed into the scans | Not ported: VCF and VCT scan the position afresh, with the same results (accepted plan of #29, 2026-12-17). Rust's VCT is about 2 times faster than Python's JIT; a profile puts most of the time in `five_cells_through` and its allocations, a follow-up candidate |
| Threat search caches (`_ThreatCache`) | Keyed by Python's Zobrist hash | `ThreatCache` keyed by Rust's Zobrist hash (see Zobrist keys), the attacker and the `ThreatSpace`; the same reuse rule (a proof at the same or a greater depth, a disproof at the same or a smaller depth) |
| Threat search depth | `int`; `depth - 2` may go negative | `u32` with `saturating_sub(2)`; a depth of 0 or below finds nothing in both, after the same budget check |
| `classify_vcf_breakers` with an occupied or off-board candidate | Played anyway (`SearchState.make` does not check), which corrupts the state | Skipped |
| `_vct_defence_moves_state` with an occupied attack | The attack is played anyway | Only the three's own defence cells |
| Threat searches for `Stone.EMPTY` | Undefined | `vcf`, `vct` and `vct_defence_moves` find nothing beyond the three cells; `classify_vcf_breakers` returns no breakers |
| PNS result (`pns_threat_status`) | `(PNSStatus, Move \| None)`; `board` may be a `Board` or a `SearchState`; keyword arguments | `PnsStatus::{Proved(move), Disproved, Unknown}` (a proof always carries its move) on a `&mut SearchState`, the limits in `PnsLimits` with Python's defaults (decision 2026-12-17, #30, option S) |
| PNS nodes (`_PNSNode`, `_NodeTable`) | Objects keyed by Python's Zobrist hash | An arena of nodes with indices, keyed by Rust's Zobrist hash: the same graph except on a 64-bit collision. The scan context is not ported here either (see above); expansions read the threats from a pattern map kept up to date move by move, with the same results (ADR 0007, #67). VCF, VCT and quiescence read them from the same map or scan the board, also with the same results and clock reads (#73) |
| PNS `stop` event and `SearchBudget.with_stop` | A probe stops when an event is set; the events are set once every earlier verdict is known | No events: a parallel probe's budget also ends when a candidate before it has no win in scope (the crate-private `Stop`, #68). The chosen candidate is the same, later probes stop sooner |
| `SearchBudget.child` on a budget built on the `UNLIMITED` clock | Python's `UNLIMITED` reads `time.monotonic` | Rust's `UNLIMITED` clock always returns 0, so a child of it never expires for a positive limit; callers with a time limit pass a real or counting clock |
| `probe_in_order` | `(score, move)` candidates (the score unused), a `float` deadline or a `SearchBudget`, `threads`; `ProbeResult.lost` a set of cells; `Verdict.SAFE` alias | Moves only, a `SearchBudget` only; `threads > 1` is a function of its own, `probe_in_parallel` (#68, replaces decision 2A in #27), whose probes measure the budget's remaining time on the real clock even when the caller's clock is injected; `lost` a `Vec<Move>` in probe order without repeats; no `SAFE` alias. A candidate that cannot be played is skipped and not counted (Python plays it anyway). Decision 2026-12-17, #31, option A |
| `compare_breakers` | `durable` and `breakers` lists, keyword arguments, `rank(moves, budget)`; an empty `breakers` raises; diagnostics notes | `&Breakers` (from `classify_vcf_breakers`), the probe options in `DefenceLimits` with Python's defaults, `rank` an `FnOnce(&[Move], SearchBudget) -> Move` called at most once; `None` for no breaker; no diagnostics. Decision 2026-12-17, #31, option A |
| `_scored_moves` | `float` scores; `ScoringTimeout` is a `SearchTimeout` | `i64` scores (every JIT score is an integer, which the generator checks); `ScoringTimeout` is its own error type. A move that cannot be played is left out |
| `SearchBudget.remaining` | Reads `time.monotonic` also on `UNLIMITED` | Reads the budget's clock once; `UNLIMITED`'s returns 0, so its `remaining()` is infinite, as in Python |
| `AlphaBetaBrain.choose_move(parent_budget=...)` | Re-raises `SearchTimeout` to the budget's owner when no iteration completes on a budget with a deadline; takes a diagnostics `session` | `search_on_budget` returns `Err(BrainError::Timeout)` (without the node count Python leaves in `node_count`); no session. On `SearchBudget::UNLIMITED`, whose clock never moves, the brain's `time_limit_s` is not kept (Python's `UNLIMITED` reads `time.monotonic`); callers with a limit pass a real or counting clock. Decision 2026-12-17, #39 |
| `AlphaBetaBrain.search_defence` | `moves[0]` raises on an empty list; occupied moves are played anyway; opens a `defence` diagnostics span | `None` for an empty list (after leaving out unplayable moves), an empty `stone` or an invalid depth; no span. Decision 2026-12-17, #39 |
| `ThreatBrain` | `probe_threads > 1` probes replies in parallel; `gomoku play` uses 4 threads when the GIL is off and the host has 4 CPUs; diagnostics (`decision_path`, notes, threat counts) and Logfire | `probe_threads > 1` probes replies in parallel (#68). Each thread keeps VCF and VCT results of its own (Python's threads share them), which changes the time, not the verdicts. Python's reserve of up to 30 ms for garbage collection pauses is left out. `gomoku play` keeps the default of 1 thread. As in Python, the move is the one of a single thread unless a time limit cuts the probes off. Of the diagnostics only the `decision_path` is ported (#46). Moves and clock reads equal Python's on the counting clock; on a real clock Rust searches further in the same time, so moves may differ (#20). The fallback's VCF and PNS settings are ported (#33); its file book waits for #34 |
| `ThreatBrain` fallback depth | Built from only the keys set in `[fallback]`, so a table without `depth` keeps the top-level `depth`; `resolve_brain` (aliases, CLI) passes the table's full `model_dump()`, in which `depth` (4) is always set | `ThreatSettings::fallback_settings` follows `resolve_brain`: no table, the top-level `depth`; a table, its `depth` (default 4). A Python caller building `ThreatBrain(fallback={...})` in code without `depth` gets the top-level depth instead (#32) |
| `defence_search_time_s` of `threat` | No such setting; a `gomoku.toml` that has it is refused | Rust only (#113), default 0: every move and clock read as in Python. Above 0 the fallback searches the replies to the opponent's forced win and the one it prefers is probed first, so moves may differ. It is written with the brain's settings in recordings, whose settings Python reads as a free dictionary; it is server-only, so the REST API does not show it and refuses it in a request |
| `alphabeta` settings in code | 28 flat fields in one pydantic model | The same names in `gomoku.toml`, overrides, recordings and the REST API; in Rust code the null move, LMR, early game and breaker probe settings are grouped (`NullMove`, `Lmr`, `EarlyGame`, `BreakerProbes`, #97). A disabled group keeps its values, as Python does |
| `lookup_opening_book(board, stone)` | `stone` is accepted and not used | `lookup_opening_book(board)`: no `stone` parameter (the fixture checks that Python's answer never depends on it) |
| Quiescence scores and windows (`alphabeta_quiescence`) | `float`, windows `±inf` | `i64` (every value is an integer: the win score, the clamped evaluation, 0); open bounds `±i64::MAX`. The evaluation cache is keyed by Rust's Zobrist hash, so it can differ only on a hash collision. The VCF probe (`qs_vcf_depth > 0`) is ported (#33), with its own cache cleared above 500,000 entries; the time budget is checked at every call, as in Python (#20) |
| `alphabeta` search (`AlphaBetaBrain`) | `float` scores and `±inf` windows; time limit, root VCF, selective PNS, `search_defence`, file opening book, diagnostics | `i64` scores, open bounds `±i64::MAX` (Python builds `-alpha - 1` and `-beta + 1` only from finite bounds, so the values agree). The root VCF pre-check and the selective PNS are ported (#33), the file book not yet (#34); the time limit is (#20), and parent budgets through `search_on_budget` and `search_defence` (#39); The registry checks Python's ranges (#19); `AlphaBetaSettings` set in code is not checked. `search` reports the last completed iteration's score (0 for an emergency move), which is not a parity value, and Python's `node_count`, which is one only on the counting clock (`alphabeta_timeout.json`) |
| `TranspositionTable(max_entries=0)` | `ValueError` | Capacity raised to 1 (no setting reaches it; the search uses the default 500,000) |
| Evaluation scores | `float` (integer values) | `i64`; every term is an integer below 2^53, so comparisons and ties are identical |
| `random` brain | Unseeded `random.choice` | Seeded `SplitMix64`; not part of move-for-move parity (decision 2026-12-16) |
| Brain on a full board or with `Stone.EMPTY` to move | `AssertionError` or undefined | `BrainError::NoMove` from `choose`; `Player::get_move` panics (outside its contract) |
| `GOMOKU_*` overrides of single settings | Supported | `GOMOKU_CONFIG`, and for `gomoku-api` the `[api]` settings it uses, e.g. `GOMOKU_API__RATE_LIMIT_COMPUTE`, with lists as JSON (#94); other variables are ignored. The names are read in capitals only, Python's in any case |
| Engine worker (`match_worker.py`, `gomoku engine`, #44) | Warms the brain up before `ready` (JIT); `profile` op; `runtime` in `ready` with `GOMOKU_MATCH_PYTHON`; errors as `ExceptionType: message`; a `rev=` is `git archive` of `packages/` run with `PYTHONPATH`, and reads that revision's `gomoku.toml` | No warm-up (nothing to compile); `profile` is an unknown op; no `runtime`; errors are the Rust port's messages; a `rev=` is built with `cargo build --release` into a per-commit cache in a per-user directory (`~/.cache/gomoku-match`, not the shared temporary directory), a `rev` starting with `-` is rejected, and the engine reads the config of the current directory or `config=`. Labels list nested override keys in sorted order (`toml::Table`), Python in the order typed. Requests and replies otherwise have Python's shape |
| `match` openings | `random.Random(seed).sample` (Mersenne Twister) | A partial Fisher-Yates shuffle on `SplitMix64` (decision 2B in #43): the same rules (distinct, no five, quiet filter), other openings for the same `--seed`, so match results are compared within one implementation. `--seed` is an unsigned 64-bit number; a negative seed is a usage error |
| `match` with an opening square that does not fit the board (e.g. `--board-size 5 --opening-spread 3`) | A pydantic or index error | `error: A 7x7 opening area does not fit a 5x5 board; lower --opening-spread`, exit 1 |
| `match` errors after the first | The thread pool plays the games already queued before the error surfaces | The first engine error stops the queue; games already running finish, then every engine is killed |
| `match` likelihood of superiority | `math.erf` from the C library | glibc 2.39's `s_erf.c` ported, so the result equals Python's bit for bit on Linux (checked against CPython on 400,000 arguments); Python on another C library (macOS) may differ in the last bit |
| `match` `--move-timeout` | Any float; a negative one fails in `select` | Negative, NaN or too large: usage error, exit 2 |
| `match` diagnostics paths | `paths` filled by `play_game(..., diagnostics=True)` (review) | The same: `review` asks for paths, `match` leaves `paths` empty |
| `review` escalations | `mcts` gets `more_iterations` | `mcts` is not ported (an unknown brain), so there is no `mcts` variant; `random` and `alphabeta_basic` get only `repeat`, as Python gives unknown types. `pns_time_s` is always written as a float, also when the settings reply holds an integer (engines send a float) |
| `review` oracle and openings | The oracle is a `random` engine from A's revision, `--oracle-rev REV` or the working tree; openings as `match` (Mersenne Twister) | The same rules, with the Rust binary of that revision, but the oracle is a status-only engine (`gomoku engine` without `--brain`, #61; a revision from before #61 is started with `--brain random`). Its status replies equal a `random` engine's, so the reports do not change; openings as Rust's `match` (`SplitMix64`), so a review is compared within one implementation. Live reviews do not match Python's numbers (openings and wall-clock budgets differ); parity is checked on recorded answers (`review.json`) |
| `review` errors | A missing setting in `escalations` raises `KeyError`; a bad `--escalate-timeout` fails later | `` error: Cannot escalate TYPE: missing field `...` ``, exit 1; a negative, NaN or too large `--escalate-timeout` or `--move-timeout` is a usage error, exit 2; `--seed` is an unsigned 64-bit number, as in `match` |
| `review` errors after the first | The thread pool reviews the games already queued | As `match`: the first error stops the queue, every engine is killed |
| Diagnostics (`MoveDiagnostics`) | Notes, threat counts, search statistics, top candidates, `alternative_best`, `.diag.jsonl` files, and `decision_path`; the candidate ranking after a search (`alphabeta.py:358`, `:364`) and a note in `ThreatBrain.choose_move` (`threat.py:152`) read the search clock | Only `decision_path` (`DecisionPath`, `Decide`, #46), always computed and free. The diagnostics' clock reads are not ported, so on a counting clock Rust follows Python's run without diagnostics; `decision_paths.json` was made so. The file opening book's `instant_win` / `instant_block` override waits for #34 |
| CI workflows (`review.yml`, `match.yml`) | `review.yml`: 6 games, profiles `cli` and `api` (the 2 s REST API settings, plus a `test_threat_budget.py` check); `match.yml`: review gate, 300 games, 300 min timeout, and a paired mode by hand | `review.yml`: 20 games, one profile (unlimited move time); `match.yml`: review gate (20 games), 1000 games, 60 min timeout, no paired mode. Game counts sized to Rust's speed (decision 2026-12-18, #48) |
| Repository `gomoku.toml` | At the repository root: `[game]`, the aliases `minimax`, `negamax`, `alphabeta`, `alphabeta_depth_6`, `threat`, `mcts`, and `[evaluation]`, `[bitboard]`, `[recording]`, `[diagnostics]` | At the repository root (#59) with the same `[game]`, `[recording]`, `[diagnostics] top_candidates` and alias values, except `[brains.alphabeta]` `depth` (6, Python 4), `qs_vcf_depth` (6, Python 12) and `time_limit_s` (10, Python 120), tuned with the Rust engine (#82), and `defence_policy` (`constrained`, Python's default `baseline`, #121), and `[brains.threat]` `pns_nodes` (480,000, Python 120,000) and `probe_threads` (4, Python's default 1), also tuned with it (#69), `defence_search_time_s` (1, not in Python, #113), and `[brains.threat.fallback]`, also tuned with it (#93): `depth` (7, Python 5), `eval_ordering_depth` (3, Python 11), `max_candidates` (20, Python 12), `time_limit_s` (10, Python's default 0), `qs_vcf_depth` (6, Python's default 0), `threat_extensions` (2, Python's default 0), and `null_move_pruning` and `lmr` (on, off by default in Python); `mcts` left out (not ported), `alphabeta_depth_6` left out (decision 2026-12-22, #81; Python's alias is still replayed from the fixtures), `[evaluation]` and `[bitboard]` left out (Python-only switches), `[diagnostics]` file output not ported; `[api]` with Python's defaults added; comments adapted. `repository_config.rs` asserts the settings, alias tables included, equal the Python fixture's without these two aliases and with the tuned values. CI runs with an alias-free `.github/gomoku-ci.toml`, Python's CI with its aliases |
| REST API endpoints (`gomoku-api`, #76, #77, #78, #130) | `/v1/move`, `/v1/brains`, sessions, evaluation and analysis, `/healthz`, `/versions`, OpenAPI pages | `/v1/move`, `/v1/brains`, `/v1/brains/{name}/settings`, `/v1/evaluate`, `/v1`, `/v1/openapi.json`, `/versions` and `/healthz`; no sessions, analysis or HTML pages. A path with an extra final `/` is 404; Python redirects it |
| REST API reply over `rate_limit_default` | `{"error": "Rate limit exceeded: 120 per 1 minute"}` without `Retry-After`: `slowapi` skips Python's own error handler, which only the move limit reaches (a defect) | The reply of the move limit for both: a 429 `rate_limit_exceeded` with `Retry-After: 60` (#78) |
| REST API `rate_limit_default` | Counted per path, so each `{name}` in `/v1/brains/{name}/settings` on its own | Counted per endpoint, all names together: a client cannot create counters |
| REST API invalid `[api]` settings | An invalid rate limit fails at the first request; any text is an origin | The server does not start and names the setting. An origin is `*` or `scheme://host[:port]` in lower case; what never matches (a final `/`, `http://*.example.com`) is an error, and so is `null`, which any sandboxed page sends |
| REST API clients | uvicorn trusts `X-Forwarded-For` from the peers in `FORWARDED_ALLOW_IPS` (default 127.0.0.1; `*` for all, as in Python's image) and takes any text as the client | Trusted are this machine (also `::1`) and `[api] trusted_proxies` (#94), without a `*`; a text that is not an address is ignored. When every address is trusted, both take the first one, Rust not a loopback one |
| REST API CORS preflight | Refused origin: 400. All methods are listed. An `OPTIONS` request that is not a preflight goes to the endpoint (405) | Refused origin: 200 without `Access-Control-Allow-Origin`, which a browser refuses too. The requested method is repeated. With `cors_origins` set, every `OPTIONS` request is answered as a preflight (`tower-http`) |
| REST API percent-encoded paths | Decoded before the endpoint is looked up: `/v1/%62rains` is `/v1/brains` | Only `{name}` is decoded; the rest must be written plainly, else 404 |
| REST API replies for `/v9` | Without `X-Request-ID` | With it |
| REST API `engine` in the settings of a brain (#124); `settings` and `engine` in the reply to a move (#126) | `engine` in the settings since dominik-skorka/gomoku#256, after the reference commit; in the reply to a move with dominik-skorka/gomoku#257 | `engine`: `name` (`gomoku-rs`), `version` and `revision`, the commit from `GOMOKU_BUILD_REVISION` or `unknown`. `settings`: what the move was played with, without the server-only settings |
| REST API `POST /v1/brains/{name}/settings` (#130) | With dominik-skorka/gomoku#258, after the reference commit; `detail.fields` names every setting that is not valid | `fields` names the first one that is unknown or out of range, because the parser stops there, or every changed server-only setting |
| REST API `probe_threads` of a request | Cut to the server's own value for that brain, 1 in Python's `gomoku.toml` | The same rule; `threat` in this repository's `gomoku.toml` has 4 (#69, #146) |
| REST API contract (#163) | `v1` with the names and forms that FastAPI gives | A `v1` of its own: operation names such as `chooseMove`, errors as below, all of them in the document. `crates/gomoku-api/tests/contract.rs` checks replies against it. `released` in `/versions` is the date of its last incompatible change |
| REST API description of `probe_threads` | Ends with advice on free-threaded Python and the GIL | Without that sentence: Rust threads always run in parallel (#77) |
| Boards 3x3 and 4x4 ([ADR 0009](adr/0009-tic-tac-toe.md), #178) | Refused: the smallest board is 5x5 | Boards in `GameConfig`, `gomoku.toml`, `gomoku play`, recordings and the REST API; `match`, `review` and `gomoku engine` still start at 5x5 |
| A brain in a game with another `win_length` than 5 (#178) | Plays and looks for five in a row | `gomoku play`: usage error, exit 2. REST API, whose `POST /v1/move` has a field `win_length` (default 5): 422 `unsupported_game`, also for `POST /v1/evaluate` below 5x5 |
| REST API brains | `mcts` | `mcts` is not ported and `alphabeta_basic` is Rust only: both, and aliases of them, are unknown brains (404) and not in `available` (decision 2026-12-22, #75) |
| REST API `board.grid` of the wrong shape | Smaller than `size`: 500 (`IndexError`, a defect); larger: the cells outside the board are ignored | 422 with the problem `grid_shape` at the grid, or at each uneven row; an empty or missing grid is an empty board in both |
| REST API extra keys of `board`, e.g. `occupied` | Accepted and ignored | The same; `occupied` is not in the document |
| REST API errors (#163) | `{"detail": ...}` with a text, an object (`error`, `message` and more) or pydantic's list (`type`, `loc`, `msg`, `input`, `ctx`) | Problems of RFC 9457 with `code` ([API.md](API.md#errors)). Status, `code` (Python's `error`), and `code` and place of each problem of a body (`type`, `loc`) are Python's; the texts are our own. The name and the limit that Python gives in fields are in the text. `server_only` is `fields`, which also names a setting that is unknown or out of range |
| REST API numbers in a request | Exact integers; `NaN` and `Infinity` are JSON to Python | A number of 10^15 or more is rejected at the same place, but its `code` may be another (integers above 64 bits are read as floats, e.g. `int_parsing_size` instead of `less_than_equal` for a board size); `NaN` and `Infinity` are `json_invalid` (422) |
| REST API position of a JSON error | In `loc`, in characters | Line and column in the text; `pointer` is `#` |
| REST API body size | No limit | 256 KiB, then 413 (the largest board is a few kB). In a grid larger than 25x25 only the first 25 rows and columns are checked cell by cell, which bounds the errors that a grid can cause. Other parts of a request are answered in full: 256 kB of unknown keys give a reply of about 2 MB |
| REST API body encoding | UTF-8, UTF-16, UTF-32, with or without a byte order mark; undecodable bytes are 400, a lone surrogate (`"\ud800"`) as a brain name is 500 | UTF-8 without a byte order mark; anything else is `json_invalid` (422), as is JSON nested more than 127 levels deep or a number too large for a float (`1e400`) |
| REST API small differences | `HEAD` is 405; a brain name in a path is decoded before the path is matched, so an alias with a `/` or an empty name has no settings page, and bytes that are not UTF-8 are an `unknown_brain`; an integer written as `"0__2"` is accepted (leading zeros and underscores); a content type may have non-ASCII parameters | `HEAD` is 200 for `GET` endpoints; the path is matched first, so such aliases have their page (`/` written as `%2F`), and a name that is not UTF-8 is "Not Found" (404 in both); `"0__2"` is rejected (the rule for `gomoku.toml` above); such a content type is not JSON (422) |
| REST API move diagnostics | `diagnostics: true` fills the reply's `diagnostics` | No such field: a request with it is 422, like any unknown field (#163) |
| REST API parallel searches | `[api] max_parallel_searches`, by default one per core of the machine (up to 40 threads before gomoku#288) | The same setting; by default one per CPU core, a CPU limit of the container included. A further request waits up to the time limit and one second and is then a 429 `server_busy`, as in Python (#146). The time limit starts with the search (decision 2026-12-22, option A in #76, [ADR 0008](adr/0008-rest-api.md)). One client address gets only `max_searches_per_client` of them, by default half, and a search stops when its client disconnects; Python has no such share and searches on (#164) |
| CLI commands | `play`, `playback`, `analyze`, `match`, `review`, `bench`, `generate-book` | `play`, `playback`, `match`, `review` |
| `play` options | Also `--diagnostics`, `--diagnostics-dir`, `--opening-book` | Not accepted (later phases); `--seed N` added to seed random players (decision 2026-12-16) |
| Usage error format | click: `Usage:` line first, then `Error: Invalid value for '--black': ...` | clap: `error: invalid value for '--black': ...`, then the usage line; same exit code 2 and the same message after the option name |
| Invalid setting value on the command line | pydantic's message, e.g. `depth: Input should be less than or equal to 10` | The `gomoku.toml` message of the Rust port, e.g. `depth: must be 1-10` |
| Dotted keys (`fallback.depth=8`) | Reach nested settings tables | The same for `threat` (#32), with Python's messages for unknown keys and values that are not tables; brains without nested tables reject them with Python's messages |
| `--board-size` smaller than `[game] win_length` | Traceback (pydantic error), exit 1 | Usage error, exit 2 |
| Config file errors, closed keyboard input | Traceback, exit 1 | `error: ...` on stderr, exit 1 |
| `playback` with stdin not a terminal | Fails (`termios`) | Line commands `n`, `p`, `q`; end of input quits (decision 2026-12-16) |
| `playback` of a recording with an illegal move | Fails when that move is reached | Rejected before anything is shown, exit 1 |
| Ctrl+C in `playback` | Ignored in raw mode (shows the position again) | Quits |
| Long lines | Rich wraps at the terminal width (80 columns when piped) | Not wrapped |
| Colours | Rich styles | The same styles as ANSI codes, only when stdout is a terminal |

## Reporting a mismatch

A mismatch is a defect in one of the two implementations until proven
otherwise (AGENTS.md P2). Report it in an issue with the position (move
list), board size, win length or settings, side to move, both results, and
the fixture case name. Do not change a fixture to make Rust pass.
