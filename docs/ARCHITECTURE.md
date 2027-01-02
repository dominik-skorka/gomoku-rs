# Architecture

`gomoku-rs` ports the Python implementation
[`dominik-skorka/gomoku`](https://github.com/dominik-skorka/gomoku) to Rust.
The Python code at the reference commit in [PARITY.md](PARITY.md) is the
specification; this document maps the Rust code onto it.

## Crates

Four crates; the libraries `gomoku-core` and `gomoku-brain` know nothing of
the two programs built on them
([ADR 0001](adr/0001-workspace-layout.md)).

```mermaid
flowchart TD
    cli["gomoku-cli<br/>binary gomoku: play, playback, match, review"] --> brain["gomoku-brain<br/>brains, evaluation, move generation"]
    api["gomoku-api<br/>binary gomoku-api: REST API"] --> brain
    api --> core
    cli --> core["gomoku-core<br/>board, rules, game loop, settings, recordings"]
    brain --> core
```

| Crate | Responsibility | Python counterpart |
|---|---|---|
| `crates/gomoku-core` | `Board`, rules and win detection, `Game` loop, `Settings` from `gomoku.toml`, `GameRecorder` and recordings | `packages/gomoku` |
| `crates/gomoku-brain` | `random`, `minimax`, `negamax`, `alphabeta_basic` (Rust only), `alphabeta` (search core, #18), `threat` (#32), `tictactoe` (Rust only, #179); the `Evaluator` and `MoveGenerator` traits and their implementations; brain aliases | `packages/gomoku-brain` |
| `crates/gomoku-cli` | `gomoku play`, `gomoku playback`, `gomoku match` (#45), `gomoku review` (#47); the engine worker for `match` and `review` (`gomoku engine`, #44) | `packages/gomoku-cli` |
| `crates/gomoku-api` | `POST /v1/move`, `GET /healthz` (#76); `GET /v1/brains`, `GET /v1/brains/{name}/settings` (#77); `POST /v1/evaluate`, versions, OpenAPI, rate limits, CORS (#78); `POST /v1/brains/{name}/settings` (#130) | `packages/gomoku-fastapi` |

Benchmarks are examples of `gomoku-brain` (no `cargo bench`). The speed check in
CI counts the instructions of `threat_bench` and `alphabeta_bench` at the base and
the head of a pull request (`tools/speed/`, #103); times are never a gate:
`bench_depth3` (the depth-3 searches), `pns_bench` (proof-number search
time and peak memory) and `threat_bench` (#54: VCF depth 20, VCT depth 12
and PNS at 10,000 nodes on 200 seeded random-playout positions, both
sides; prints the best time and a checksum of the moves found, so runs on
two revisions prove the same answers). Run one with
`cargo run --release -p gomoku-brain --example threat_bench`; `-- 20 1`
takes 20 positions and one run, small enough for `valgrind --tool=callgrind`.
`alphabeta_bench` (#73) does the same for `alphabeta` decisions that reach
the main search, with the shipped alias, the alias as it was before #82
(depth 4) and the built-in defaults; its checksum covers the node counts too.

## Interfaces

`BrainSpec::plays` says which games a brain plays; the REST API and `gomoku play`
ask it before they start one. Boards start at 3x3, `tictactoe`
plays three in a row on 3x3, and every other brain five in a row only, so from 5x5 ([ADR 0009](adr/0009-tic-tac-toe.md)).

The traits mirror the protocols of Python's `gomoku/interfaces.py`. A brain
is a `Player`, as in Python; the searches depend only on `Evaluator` and
`MoveGenerator`, as generic parameters ([ADR 0005](adr/0005-strategy-traits.md)).

```mermaid
classDiagram
    direction LR
    class Player {
        <<trait, gomoku-core>>
        name() &str
        get_move(&Board, Stone) Move
    }
    class GameObserver {
        <<trait, gomoku-core>>
        on_move(Stone, Move)
        on_game_end(&GameResult)
    }
    class BoardView {
        <<trait, gomoku-core>>
        size() usize
        cells() Slice~Stone~
        stone_count() usize
    }
    class SearchBoard {
        <<trait, gomoku-core>>
        make(Move, Stone) Result
        unmake() Option
    }
    class Evaluator {
        <<trait, gomoku-brain>>
        evaluate(&dyn BoardView, Stone) i64
    }
    class MoveGenerator {
        <<trait, gomoku-brain>>
        candidates(&dyn BoardView, Stone) Vec~Move~
    }
    class MinimaxBrain~E, G~
    class NegamaxBrain~E, G~
    class AlphaBetaBasicBrain~E, G~
    class AlphaBetaBrain~E, G~
    class RandomBrain
    class KeyboardPlayer
    class GameRecorder
    class PatternEvaluator
    class RadiusGenerator
    class Board
    class SearchState
    Player <|.. MinimaxBrain
    Player <|.. NegamaxBrain
    Player <|.. AlphaBetaBasicBrain
    Player <|.. AlphaBetaBrain
    Player <|.. RandomBrain
    Player <|.. KeyboardPlayer
    GameObserver <|.. GameRecorder
    Evaluator <|.. PatternEvaluator
    MoveGenerator <|.. RadiusGenerator
    BoardView <|-- SearchBoard
    BoardView <|.. Board
    SearchBoard <|.. SearchState
    Evaluator ..> BoardView : reads
    MoveGenerator ..> BoardView : reads
    MinimaxBrain --> Evaluator : E
    MinimaxBrain --> MoveGenerator : G
    NegamaxBrain --> Evaluator : E
    NegamaxBrain --> MoveGenerator : G
    AlphaBetaBasicBrain --> Evaluator : E
    AlphaBetaBasicBrain --> MoveGenerator : G
    AlphaBetaBrain --> Evaluator : E
    AlphaBetaBrain --> MoveGenerator : midgame, early
    AlphaBetaBrain ..> SearchState : searches on
    Game --> Player : black, white
    Game --> GameObserver : observers
```

Each brain lives in its own module (`minimax.rs`, `negamax.rs`,
`alphabeta_basic.rs`, `alphabeta.rs`, `random.rs` in `crates/gomoku-brain/src/`), like
Python's `minimax.py` and `negamax.py`; what the searches share
(`SearchSettings`, `TimedSearchSettings`, `SearchOutcome`, depth limits, win scores) is in
`search.rs`, and the strategy traits with their implementations in
`strategies.rs`. A new brain gets a new module (decision 2026-12-16).

`BoardView` and `SearchBoard` mirror Python's read-only and make/unmake
board protocols ([ADR 0006](adr/0006-search-board.md)). `Board` is a
`BoardView`; `SearchState` (`search_state.rs`) is the `SearchBoard` of the
`alphabeta` port, with an incremental Zobrist hash, and `zobrist.rs` holds
the keys and the `TranspositionTable`. The move ordering of the
`alphabeta` port is in free functions over `&dyn BoardView`, ported from
Python's JIT kernels (#16): `line_patterns.rs` (fours and threes through a
cell; the 0-3 cells found come back as a stack-held `Cells<N>` that derefs
to `&[Cell]`, so these innermost helpers allocate nothing, #54;
`five_cells_through` walks the cell slice by index, #58),
`alphabeta_ordering.rs` (wins, threats, forks, the urgent move),
`priors.rs` (pattern priors, shared later with MCTS) and `opening.rs`
(board symmetries and the opening book). The quiescence search is the
free function `quiesce` in `alphabeta_quiescence.rs` (#17), generic over
the `Evaluator` through its `QuiesceCtx`, which also carries the VCF probe
at the leaves (`qs_vcf_depth`, its own `ThreatCache`; #33). The stages
before the main search are free functions in `alphabeta_root.rs` (#33):
`root_vcf` (an instant win, our VCF, a breaker of the opponent's VCF,
ranked through a `rank` closure that is the brain's `search_defence`) and
`selective_pns`. The threat scans of the
`threat` phase start in `threat_detect.rs` (#28): winning cells, fours and
threes with their defences, the short-circuit checks and
`probe_immediate`, ported from the JIT kernels. Every scan iterates
`candidates::near_cells` (#58): the empty cells within distance 2 of a
stone, kept as one bit mask per row and built in one pass over the board,
with no list collected (`candidates::radius` is the same cells as a
`Vec`). The VCT defence moves need "does this move give the defender a
four?" for every candidate; `FoursBefore` (#58) scans the board once
before the loop and then checks only the lines through the candidate,
which its documentation proves equal to the full scan; `evaluate::find_fork_cells`
finds the opponent's fork cells and `threat_space.rs` holds the
`ThreatSpace` the forced-win searches take. `threat_search.rs` (#29)
holds the VCF and VCT searches on a `SearchState` with make/unmake, the
VCT defence moves and the classification of VCF breakers; a
`ThreatSearch` value carries what one decision shares between them, the
VCF and VCT caches and the `SearchBudget`. `pns.rs` (#30) is the
proof-number search in threat space: nodes in an arena (`Vec` and
indices) with a table from Zobrist hash to node, so transpositions share
a node; one `SearchState` follows the selected path, replaying only its
changed suffix. A `PatternMap` (`pattern_map.rs`, #67) follows the same
path and holds, for every cell, side and line, the number of its pattern
(one of 3^8 for the eight neighbours); a move changes at most 32 cells,
and an expansion reads fives, fours and threes from a table instead of
scanning the board ([ADR 0007](adr/0007-incremental-threats.md)). A
`SearchState` can keep the same map (#73): the `alphabeta` main search
turns it on when it starts, a VCF on its first position with a four to
play, and VCF, VCT and quiescence then read it through the state; without
it the state scans the board. PNS takes the map from the state and gives
it back at the end, so no move updates two maps. It
runs on `SearchBudget::child(max_time_s)` of the caller's budget and
returns `PnsStatus` (`Proved(move)`, `Disproved`, `Unknown`). `probe.rs`
(#31) runs the defence loop both brains end with:
candidates played in order and handed to a probe closure until one
leaves the opponent no win in scope. With `probe_threads` above 1 (#68)
`probe_in_parallel` runs it on scoped threads (`std::thread::scope`), each
with its own copy of the `SearchState` and its own VCF and VCT results.
The threads take the candidates in order; one with no win in scope stops
only the probes after it, through a stop condition in their
`SearchBudget`, so the choice is the serial loop's. A `Clock` cannot be
shared between threads (the tests count its reads), so these probes
measure the remaining time on the real clock. `defence.rs` (#31) chooses among
the breakers of the opponent's VCF by the `DefencePolicy`, probing them
with PNS and leaving the final ranking of `constrained` to a `rank`
closure from the brain. Both take back every move on every exit,
timeouts included.
Evaluators and move generators read
any `&dyn BoardView`, so a search evaluates its own board without copying
it. The `alphabeta` brain (`alphabeta.rs`, #18) puts these together: the
opening book, then iterative deepening over one `SearchState` with a
per-move transposition table, killer and history tables and a shared
evaluation cache, ordering shallow nodes by priors and deep nodes by
evaluation, and `quiesce` at the leaves. With `time_limit_s > 0` it
checks a `SearchBudget` (`search_budget.rs`, #20) where Python does: a
timeout unwinds the search as `Err(SearchTimeout)`, every move taken back on
the way, and the last completed iteration's move is played. The clock is
injected (`search_with_clock`), so tests count its reads. It takes two generator values,
for the midgame (radius 2) and the early game (`early_game_radius`), as
Python makes its generator at both radii. Two more entry points serve the `threat` brain (#39):
`search_on_budget` runs on a caller's budget (a child of it when the
brain has its own limit) and returns `BrainError::Timeout` where Python
re-raises the timeout to the budget's owner, and `search_defence` runs
iterative deepening over a given root list (no book, no prechecks, no
cap or futility at the root). `emergency_move` is public for the same
caller. minimax, negamax and
`alphabeta_basic` still search on `&Board` copies.

The `threat` brain (`threat.rs`, #32) runs Python's steps in order: an
immediate win or block, our VCF, our PNS or VCT, the opponent's VCF
(breakers by `classify_vcf_breakers`, then `compare_breakers` or probes),
the opponent's PNS or VCT when it has a four or two threes (probes of the
replies, then `search_defence` or the attack square), the opponent's fork
cells, and otherwise the `alphabeta` fallback on the move's remaining time
(`search_on_budget`), with `emergency_move` last. When the tactical time
runs out first, `reserved_defence` looks for the opponent's VCF before the
fallback, on half of the time left and at most 0.1 s, and plays a breaker
if it finds one (#66). With `defence_search_time_s` above 0 (#113, Rust
only) both answers to a forced win first run the fallback's
`search_defence` over the scored replies, for that time and at most a third
of the tactical time left, and probe the reply it prefers first (under a
time limit on half of the rest, if the order changes, so that the other
replies keep time); the
static evaluation alone picks replies that are safe but passive. The answer
to a VCF does so only with the `baseline` `defence_policy`. A private `Decision`
value holds what one move shares: both sides' `SearchState`s, the VCF
cache every search of the move reuses, and the two budgets (the tactical
steps stop 10% of `time_limit_s` early, `SearchBudget::shortened`). The
board itself is never changed; probes make and take back their moves on
the decision's own `SearchState`, or on copies of it in the parallel
probes.

### Brain settings

Every setting is listed once, in `gomoku-brain/src/settings.rs`: name,
limits, description, the field that stores it, and whether only the server
may choose it. `settings_table.rs` works through these lists:

```mermaid
flowchart LR
    list["settings.rs<br/>one list per settings struct"] --> parse["resolve_spec<br/>gomoku.toml, overrides"]
    list --> json["BrainSpec::settings_json<br/>recordings, engine replies, REST API"]
    list --> schema["settings_schema<br/>REST API"]
    list --> names["setting_names<br/>CLI override check"]
    list --> server["server_only_settings<br/>REST API"]
```

A new setting is a field of its struct, its default and one line in the list.

The lists hold the names used outside the crate, which are Python's. A Rust
field may sit elsewhere: `alphabeta_settings.rs` groups related settings
(`lmr_threshold` is stored in `lmr.threshold`), while the keys in
`gomoku.toml`, overrides, recordings and the REST API stay flat.

## Main types

| Type | Crate | Role | Python |
|---|---|---|---|
| `Stone`, `Move`, `GameConfig`, `GameResult` | core | Values; `Move` prints as `H8` | `gomoku.models` |
| `Board` | core | Immutable board; `place_stone` returns a new board or `MoveError` | `gomoku.board.Board` |
| `check_winner`, `game_status` | core | Win and draw detection | `gomoku.rules` |
| `Player` (trait) | core | `name()`, `get_move(&Board, Stone) -> Move` | `interfaces.Player` |
| `GameObserver` (trait) | core | `on_move`, `on_game_end` | `interfaces.GameObserver` |
| `Game` | core | Alternates two players, checks moves, notifies observers; `play_turn` / `play` | `gomoku.game.Game` |
| `GameRecorder`, `GameRecord` | core | Writes the recording after every move and its `.md5sum` at the end; `load_record` reads one | `gomoku.recorder` |
| `Settings` | core | `[game]`, `[recording]`, `[diagnostics] top_candidates`, `[api]`, raw `[brains]` from `gomoku.toml` | `gomoku.settings.GomokuSettings` |
| `BoardView`, `SearchBoard` (traits) | core | Read a position (`size`, row-major `cells`, `stone_count`); change it in place (`make`, `unmake`) ([ADR 0006](adr/0006-search-board.md)) | `interfaces.BoardView`, `SearchBoard` |
| `Evaluator` (trait) | brain | `evaluate(&dyn BoardView, Stone) -> i64`, leaf score ([ADR 0005](adr/0005-strategy-traits.md)) | `interfaces.Evaluator` |
| `MoveGenerator` (trait) | brain | `candidates(&dyn BoardView, Stone) -> Vec<Move>`, search order | `interfaces.MoveGenerator` |
| `SearchState` | brain | Mutable `SearchBoard` with an undo stack, an incremental Zobrist hash and, once a search asks for it, the threat map | `gomoku_brain.search_state` |
| `zobrist::{hash_board, TranspositionTable}` | brain | Rust's own compile-time keys; TT with Python's replacement and generation rules | `gomoku_brain.zobrist` |
| `alphabeta_ordering::*`, `line_patterns::*` | brain | Move classification for the `alphabeta` ordering: `check_win`, `split_threats`, `find_urgent_move`, four and three threats; `line_patterns::Cells<N>` holds their 0-3 cells on the stack | `gomoku_brain.alphabeta_ordering`, `line_patterns`, `evaluate_jit` kernels |
| `priors::compute_priors` | brain | Normalised pattern priors of candidates, bit-equal to Python's JIT kernel | `gomoku_brain.priors` |
| `opening::{Symmetry, deduplicate_by_symmetry, lookup_opening_book}` | brain | The 8 board symmetries, symmetric duplicates removed, the 15x15 opening book | `gomoku_brain.opening` |
| `alphabeta_quiescence::{quiesce, QuiesceCtx, get_threat_moves, VCF_CACHE_MAX}` | brain | Quiescence search along forcing moves (wins, mandatory blocks, fours) on a `SearchState`, with a stand-pat evaluation cache and the leaf VCF probe | `gomoku_brain.alphabeta_quiescence` |
| `alphabeta_root::{root_vcf, selective_pns, RootVcfLimits}` | brain | The stages before the `alphabeta` main search: an instant win, our VCF, the reply to the opponent's VCF (breakers classified, then compared by the `DefencePolicy`, or scored and probed with PNS), and the selective PNS of our three attacks | `gomoku_brain.alphabeta_root` |
| `threat_detect::{find_winning_move, find_four_threats, find_three_threats, has_any_four_threat, has_unblockable_four, count_distinct_three_cells, line_cells, probe_immediate, Immediate}` | brain | Threat scans over the radius-2 cells: the first cell making five, fours with their defence (unblockable first), threes with their defences (most lines first), short-circuit checks, the immediate win or block | `gomoku_brain.threat_detect`, `evaluate_jit` kernels |
| `evaluate::find_fork_cells` | brain | Empty cells where two or more threat lines of a side meet, split threes and fours optionally counted | `gomoku_brain.evaluate.find_fork_cells` |
| `threat_space::{ThreatSpace, DEFAULT_THREAT_SPACE, RUNS_ONLY_THREAT_SPACE}` | brain | The attack threats and defence replies a forced-win search considers | `gomoku_brain.threat_space` |
| `threat_search::{ThreatSearch, ThreatCache, CacheEntry, Breakers, BreakerTimeout}` | brain | VCF (`vcf`) and VCT (`vct`) forced-win searches in a `ThreatSpace` with shared caches and a time budget, `vct_defence_moves`, `classify_vcf_breakers` (durable and all breakers of the opponent's VCF) | `gomoku_brain.threat_search` (`_vcf`, `_vct`, `_vct_defence_moves_state`, `classify_vcf_breakers`) |
| `pns::{pns_threat_status, pns_threat_search, PnsStatus, PnsLimits, attack_cells, pns_defence_cells, unblockable_four_defences}` | brain | Proof-number search (PN1) for a forced win by threats within node and time limits, optionally replying at the root only with breakers of the defender's VCF; the attacker's threat cells and the defender's replies | `gomoku_brain.pns` |
| `probe::{probe_in_order, probe_in_parallel, Verdict, ProbeResult}` | brain | Candidates played in order and probed by a closure for the opponent's forced win, stopping at the first with no win in scope or when the budget has expired; on one thread or on several | `gomoku_brain.probe` |
| `defence::{compare_breakers, DefenceLimits}` | brain | The breaker to play against the opponent's VCF: durable first, probed with the opponent's PNS, the `DefencePolicy` deciding among the unknown ones (`constrained` through a `rank` closure) | `gomoku_brain.defence` |
| `alphabeta_ordering::{scored_moves, ScoringTimeout}` | brain | Moves scored by the static evaluation after playing them, best first (stable); a timeout carries the best move scored so far | `gomoku_brain.alphabeta_ordering._scored_moves`, `ScoringTimeout` |
| `PatternEvaluator`, `RadiusGenerator` | brain | Phase 1 implementations of the two traits | `gomoku_brain.evaluate`, `candidates` |
| `EvaluatorName`, `MoveGeneratorName` | brain | Python's names (`pattern`, `pattern_open3`, `radius`) for config, CLI and recordings | `gomoku.strategies` registry |
| `MinimaxBrain<E, G>`, `NegamaxBrain<E, G>`, `SearchSettings`, `TimedSearchSettings` | brain | Full-width search generic over `E: Evaluator`, `G: MoveGenerator`; Python's candidate order and tie-break; with a time limit depth by depth, the last finished one counts | `gomoku_brain.minimax`, `negamax` |
| `AlphaBetaBasicBrain<E, G>` | brain | Rust only (`alphabeta_basic`): negamax with a fail-soft alpha-beta window, no move ordering or tables; same move and score as negamax, fewer positions | none |
| `AlphaBetaBrain<E, G>`, `AlphaBetaSettings` with `NullMove`, `Lmr`, `EarlyGame` and `BreakerProbes`, `DefencePolicy`, `emergency_move` | brain | `alphabeta` with its time limit: book, the root stages, iterative deepening with aspiration, TT, null move, LMR, futility, threat extensions (the mover's fours, split or not, and blocks of an unbroken four), quiescence (with its VCF probe); Python's moves (`alphabeta.json`, `alphabeta_vcf.json`). `AlphaBetaSettings` holds all 28 fields of Python's model; settings that belong together are grouped in types of their own (#97); only the file `opening_book` is not ported (#34). `search_on_budget` (a caller's budget) and `search_defence` (a constrained root) for the `threat` brain; `emergency_move` its last resort | `gomoku_brain.alphabeta`, `gomoku.settings.AlphaBetaBrainSettings` |
| `ThreatBrain`, `ThreatSettings`, `ThreatSpaces`, `ThreatAttack`, `ThreatDefence`, `ThreatForks`, `ThreatSearchKind` | brain | The `threat` brain and its settings with the nested `threats` tables and the optional `fallback` (`AlphaBetaSettings`); `choose_with_clock` on an injected clock, `decide_move` / `decide_with_clock` with the decision path; Python's moves (`threat.json`) and paths (`decision_paths.json`) | `gomoku_brain.threat`, `gomoku.settings.ThreatBrainSettings` |
| `search_budget::{SearchBudget, SearchTimeout, Clock, monotonic_clock}` | brain | Deadline on an injected clock; `expired()` and `checkpoint()` never read it without a limit, `checkpoint()` returns `Err(SearchTimeout)` once it has passed or the search was cancelled; `child(seconds)` a shorter deadline within it; `shortened(seconds)` an earlier one without a read; `remaining()` the seconds left; `deadline()` | `gomoku_brain.search_budget` |
| `SearchOutcome` | brain | `search()` result of negamax, `alphabeta_basic` and `alphabeta`: move, score, positions searched, decision path (`alphabeta` only) | none |
| `DecisionPath`, `Choice`, `Decide` (trait) | brain | Which stage chose a move, with Python's `decision_path` names; `Decide: Player` adds `decide(&Board, Stone) -> Choice` (move and path), `None` by default, a path from `alphabeta` and `threat` (see "Decision paths"), and `decide_unless_cancelled`, which another thread can stop (#164) | `MoveDiagnostics.decision_path` |
| `TicTacToeBrain` | brain | Rust only (`tictactoe`): searches tic-tac-toe to its end for every move; its strength decides how much of that it uses; seeded `SplitMix64` among equally good moves | none |
| `RandomBrain` | brain | Seeded `SplitMix64` | `gomoku_brain.random` |
| `BrainSpec`, `resolve_spec`, `NOT_PORTED` | brain | A brain name or `[brains.<alias>]` to a validated brain (`AlphaBeta`, `AlphaBetaBasic`, `Minimax`, `Negamax`, `Random`, `Threat`, `TicTacToe`); `build(seed)` gives a `Box<dyn Decide>`, usable as a `Player`. Settings of `alphabeta` features not ported yet (also in the `threat` fallback) are rejected with `NOT_PORTED` | `gomoku_brain.resolve_brain` |
| `PlayerSpec`, `Resolved` | cli | `NAME[,KEY=VALUE...]` on the command line; `keyboard` | `gomoku_cli.brain_spec` |
| `KeyboardPlayer` | cli | Human `Player` reading `H8` | `gomoku_cli.keyboard` |

Errors are typed enums in the library crates (`ConfigError`, `MoveError`,
`GameError`, `RecordError`, `SettingsError`, `BrainError`) and in the CLI
(#55): `ParseError`, `OverrideError` and `ResolveError` (player specs),
`EngineSpecError`, `SourceError` (`rev=` builds), `ValueError` (JSON override
values), the worker's private `WorkerError` (sent as `{"error": ...}`),
`EngineError` (engine processes, the game schedule of `match` and `review`,
and review escalations), `ReplyError`, `EscalationError`, `OpeningsError` and
`PlaybackError`. Their `Display` text is Python's message. A command returns
`CliError`: `Usage` (exit code 2, printed with the usage line), `Failure` (any
error boxed through `From`, so `?` works on all of them; exit code 1) or
`Silent`. clap value parsers keep clap's `String` errors.

## `gomoku play`

```mermaid
sequenceDiagram
    participant U as User
    participant C as gomoku-cli
    participant S as Settings
    participant B as gomoku-brain
    participant G as Game
    participant R as GameRecorder
    U->>C: gomoku play --black minimax,depth=2 --white random
    C->>S: from_file(--config) or load()
    C->>C: parse player specs (spec.rs)
    C->>B: resolve_spec(alias table + overrides)
    B-->>C: BrainSpec, built into Box<dyn Player>
    C->>R: GameRecorder::new (if recording)
    loop until win or draw
        C->>G: play_turn()
        G->>B: get_move(board, stone)
        G->>R: on_move (rewrites the JSON)
        C->>U: move number, board (display.rs)
    end
    G->>R: on_game_end (final JSON + .md5sum)
    C->>U: result, recording path
```

- Options, defaults and texts follow Python's `play`; `--seed N` (Rust only)
  seeds random players, Black with `N`, White with `N + 1`.
- The recording's `provider` is the player text as typed and `settings` are
  the resolved settings in Python's field order, so Python reads Rust
  recordings (round trip in [PARITY.md](PARITY.md)).
- An illegal move from a player prints `Error: Invalid move ...` and ends the
  game with exit code 0, as in Python. Closed keyboard input ends it with
  exit code 1.

## `gomoku playback`

`load_record` reads the file; every move is checked to be legal before
anything is shown. The navigator keeps an index in `0..=moves`, rebuilds the
board up to it, and prints the board, the move line and, at the end, the
result. Keys come from a `KeySource`: `TerminalKeys` (crossterm, raw mode
only while waiting for a key) when stdin is a terminal, `LineKeys` (`n`,
`p`, `q`) otherwise ([ADR 0004](adr/0004-cli-libraries.md)).

## Decision paths

`gomoku review` (#47) finds claimed wins from the stage that chose each
move, Python's `decision_path`. Python writes it into one per-move
diagnostics record shared by nested brain sessions, either replacing the
value (`path = X`) or only if it is empty (`path = path or X`). The crate
keeps that record as a crate-internal `PathSlot` (`set`, `set_if_empty`)
and passes `&mut PathSlot` through the stages that write it:

| Writer | Writes |
|---|---|
| `alphabeta` (`run`) | `opening_book`; the root stage's path (`root_vcf` returns `instant_win`, `vcf_win`, `vcf_breaker`, `vcf_block_no_breaker` or `vcf_precheck`; `selective_pns` gives `pns_win`); `alphabeta` if still empty after the main search; `alphabeta` for the emergency move. `search_defence` writes nothing |
| `threat` (`Decision`) | `immediate_win`, `block_immediate_win`, `vcf_win`, `pns_win`, `vct_win`, `vct_aware_search`, `block_fork`; `vcf_aware_search` only if still empty |
| `threat` (`decide_with_clock`) | `threat_timeout`, `threat_fallback_timeout` (emergency moves); after the fallback `alphabeta`, which writes into the same slot, `alphabeta` if still empty, then `threat_reserved_fallback` if a tactical stage ran out of time |

The path changes no move, node count or clock read. `SearchOutcome::path`
and `ThreatBrain::decide_with_clock` return it; the `Decide` trait lets the
engine worker ask any built brain for it.

## Engine workers (`match`, `review`)

`gomoku match` and `gomoku review` (#45, #47) let two *engines* play each
other. An engine is `brain=NAME[,rev=REV][,config=PATH][,KEY=VALUE...]`
(`engine::spec::EngineSpec`; `KEY=VALUE` parts follow the `play` rules).
Each engine is a process of its own, the hidden `gomoku engine [--brain NAME]
--size N [--config PATH] [--overrides JSON]` subcommand, which speaks
Python's `match_worker.py` protocol: one JSON object per line, `ready` at
start-up, then a move per request (`{"moves": [...]}`), `{"op": "settings"}`
or `{"op": "status"}` (a PNS threat search for the review oracle), and
with `"diagnostics": true` a move reply also carries `"path"`, the brain's
decision path or `null` (`Decide::decide`), and
`{"error": ...}` for a bad request without stopping (`engine::protocol`,
`engine::worker`). Settings and request overrides go through the same
`spec::resolve` as `play`.

Without `--brain` (#61) the worker is *status-only*: it reads no settings
(`--config` and `--overrides` need `--brain`), its `ready` line has no
`brain` key, it answers `{"op": "status"}` with the default `ThreatSpace`
exactly as a brain engine does, and any other request gets
`{"error": "no brain: this engine answers only status requests"}`. The
review oracle is such a worker (`engine::spec::OracleSpec`,
`Engine::start_oracle`).

`engine::client::Engine` starts a worker, waits for `ready` and sends
requests; a reader thread forwards stdout lines over a channel, so each
request has a timeout (`recv_timeout`), after which the process is killed.
Dropping an `Engine` kills and reaps it.

Without `rev=` the worker is the running binary. With `rev=`,
`engine::source` resolves the commit, exports `Cargo.toml`, `Cargo.lock`,
`rust-toolchain.toml` and `crates/` with `git archive` into
`<cache>/<sha>/src` and builds it with `cargo build --release` into a target
directory shared by all revisions (about 20 s cold, 5 s for a further
revision); the binary is kept as `<cache>/<sha>/gomoku` behind a `.complete`
marker. A second build of the same commit waits on an advisory file lock,
which the system releases if a build is interrupted. `<cache>` is per user:
`$XDG_CACHE_HOME/gomoku-match`, else `~/.cache/gomoku-match`, so no other
user can plant a binary in it. Only revisions that have `gomoku engine` (#44
onwards) can be engines; a `rev` starting with `-` is rejected. Delete
`<cache>` to clear the cache.

## `gomoku match`

`match_cmd` ports the playing and statistics half of Python's `match.py`:

```mermaid
flowchart LR
    specs["EngineSpec A, B"] --> programs["source::resolve_program<br/>(rev= builds)"]
    seed["--seed"] --> openings["openings::generate_openings<br/>SplitMix64, no five, PNS quiet filter"]
    openings --> schedule
    programs --> schedule["schedule::play_schedule<br/>--jobs threads, one engine pair each"]
    schedule -->|"each finished game"| progress["report::Progress line"]
    schedule -->|"records in schedule order"| stats["stats::summarize"]
    stats --> report["report::format_summary, save_records"]
```

- `openings`: `pairs = ceil(games / 2)` distinct openings of `--opening-stones`
  cells from the square around the centre, drawn with a partial
  Fisher-Yates shuffle on `SplitMix64`; an opening with five in a row, or
  (with quiet openings) one in which `pns_threat_status` (3,000 nodes, 5 s)
  proves a win for either colour, is drawn again.
- `game::play_game` plays one game against two `MoveSource`s (a trait for
  "answers a move"; `Engine` implements it, tests use scripts): an illegal
  move loses, five in a row wins, `min(max_moves, size²)` moves draw. With
  `diagnostics` (`review`) each move's decision path goes into
  `GameRecord::paths`; `match` leaves it empty, as Python's does.
- `schedule::run_schedule` runs `--jobs` threads in `std::thread::scope`
  (`play_schedule` is `match`'s use of it, `review` has its own job).
  They take games from one shared index (an `AtomicUsize`), like Python's
  thread pool, and keep their per-thread resources (an engine pair for
  `match`; engines A, B and the oracle for `review`) from game to game. Finished
  games go over a channel to the calling thread, which prints the progress
  line in finishing order and keeps the records in schedule order. The
  first error stops the queue; every engine is dropped, and so killed, when
  its thread ends. A panicking game becomes an error.
- `stats::summarize` and `report` reproduce Python's numbers and text
  exactly: `py_sum` is CPython's compensated `sum`, `erf` is glibc's
  `s_erf.c` (Rust's std has none), Elo is rounded half to even, and
  `pyfmt::PyJson` writes `json.dumps(indent=1)` (Python's float `repr`,
  ASCII escapes) for `--out`.

## `gomoku review`

`review` ports Python's `review.py`. Each game is played with diagnostics
(`match_cmd::game::play_game`), then judged:

```mermaid
flowchart LR
    game["play_game<br/>with decision paths"] --> statuses["oracle verdict before<br/>every ply (status op)"]
    statuses --> classify["judge::Judge::classify<br/>missed win / block, losing move,<br/>unsound proof"]
    classify --> second["second oracle<br/>(B, space: brain)<br/>DISPUTED"]
    second --> unconverted["unconverted_wins<br/>claimed-win chains"]
    unconverted --> settle["judge::settle<br/>repeat + escalations():<br/>TUNING / BUG / unclassified"]
    settle --> report["report: tally, verdict,<br/>format_report, review_json"]
```

- `rules`: pure functions (`five_cells`, `nearby`, `escalations`,
  `describe`). `escalations` reads the few settings it builds on into
  private structs and returns typed `Overrides`; other settings are ignored,
  because an engine of another revision (`rev=`) may have different ones.
  The field order of `Overrides` is Python's key order, which the retry
  request carries.
- `judge`: the review talks to the oracle and the engines through two
  traits, `Oracle` (`status(moves, stone, screen)`) and `Retry`
  (`settings()`, `retry(moves, overrides, timeout)`). `EngineOracle` and
  `EngineSlot` answer from worker processes; an `EngineSlot` whose retry
  fails or times out kills its engine and starts a new one, as Python's
  `_EngineSlot`. Requests are built by `status_request`,
  `settings_request` and `retry_request`, shared with the parity test's
  replay implementations, which answer from Python's recorded replies and
  fail on any request that differs from Python's. `review_game` (verdicts,
  classification, second oracle, unconverted wins) and `settle`
  (escalation) are separate steps, because the second oracle and B's
  retries use the same engine.
- `report`: Python's report text, progress line and `--out` file
  (`pyfmt::PyJson`).
- `review::run`: the oracle is a status-only engine from A's revision,
  from `--oracle-rev REV`, or the running binary (`worktree`). A binary
  from before #61 rejects `gomoku engine` without `--brain` (clap exits
  with code 2), so `Engine::start_oracle` then starts it once more with
  `--brain random`, whose status replies are the same; the second
  oracle is used when B's binary differs from the oracle's or B has
  `config=`. Openings are always quiet, as in Python.

## REST API (`gomoku-api`)

The server keeps no state between requests: each one carries the whole
board ([ADR 0008](adr/0008-rest-api.md)).

A request passes these layers, and its reply passes them the other way:

```mermaid
flowchart LR
    cors["cors<br/>only with cors_origins;<br/>answers preflights"] --> versions["versions<br/>API-Version under /v1"]
    versions --> id["request_id<br/>X-Request-ID"]
    id --> client["identify<br/>client address, from<br/>X-Forwarded-For of a trusted proxy"]
    client --> limit["rate_limit<br/>rate_limit_default,<br/>one counter per endpoint"]
    limit --> handler["handler in routes"]
    client --> fallback["404 and 405<br/>not counted"]
```

So a 429 has the version, the request id and the CORS headers, and a
preflight counts for no limit. A move:

```mermaid
sequenceDiagram
    participant C as Client
    participant R as routes
    participant Q as request
    participant B as brains
    participant T as Blocking thread
    C->>R: POST /v1/move
    R->>Q: MoveRequest::parse(content type, body)
    Q-->>R: board, side, brain name, overrides
    R->>R: count the move for rate_limit_compute
    R->>B: select(name, overrides, [brains], max_time_limit_s)
    B-->>R: BrainSpec with the time cap
    R->>R: Places::take(client): wait for a place, or 429 server_busy
    R->>T: decide_unless_cancelled(board, side, flag)
    T-->>R: Move, place free again
    R-->>C: {move, brain, settings, engine}
```

- `request.rs` validates the JSON by hand, so that one reply lists every
  problem with its place and pydantic's error type, in Python's order.
- `brains.rs` hides `alphabeta_basic` and `mcts`, writes the overrides over
  the alias's table (a nested table is replaced whole) and lets
  `resolve_spec` validate the result. The settings of
  `server_only_settings` belong to the server: a request that changes one is
  refused, and a replaced `fallback` keeps the server's values. Then it caps
  the search time with `[api] max_time_limit_s` and `probe_threads` with the
  server's own value.
- The two `GET /v1/brains` endpoints publish `settings_schema` and, after
  the same lookup and time cap as a move, `BrainSpec::settings_json`, both
  without the server-only settings. A `threat` brain without a `fallback`
  table shows only that table's time limit, because the rest follows the
  brain's own `depth`. The settings come with `engine`: program, version and
  commit (#124), so that a saved game can say what played. The commit is read
  at the start from `GOMOKU_BUILD_REVISION`, which the image sets; compiled
  in, it would rebuild the crate for every commit. A move's reply has both
  too (#126), with the settings of its `BrainSpec`: only the server knows them
  after overrides, defaults and time cap. There the fallback is shown whole.
- `POST /v1/brains/{name}/settings` (#130) answers whether the settings of
  an old game are still valid: the lookup of a move with these overrides, up
  to the settings its reply would show, without the search. A refusal is the
  move's.
- `places.rs` holds a semaphore with one permit per CPU core, or as many as
  `[api] max_parallel_searches`, and one for each client that searches or waits,
  with `max_searches_per_client` permits. A request waits for a permit of its
  client and then for a common one, together up to the time limit and one
  second, because by then a search that runs now has ended, and is then a 429
  `server_busy`. A client that disconnects while it waits loses its turn.
- A search runs through `spawn_blocking`, so other requests are answered
  meanwhile. When the client disconnects, the handler is dropped and sets the
  flag of `Decide::decide_unless_cancelled`, which ends the search at its next
  checkpoint. The search owns its permits, so a place is free only once the
  search has ended. A panic in a search is a 500 for that request only.
- `error.rs` turns an `ApiError` into the status and a problem of RFC 9457
  with a `code` ([API.md](API.md#errors)).
- `request_id.rs` puts `X-Request-ID` on every reply that is not a preflight's.
- `rate_limit.rs` counts requests in fixed windows, one map from client
  address to window per limit and endpoint; ended windows are removed. The
  time is an argument, so the tests do not wait. `identify` finds the client
  once per request. It is the peer, unless `proxies.rs` trusts the peer (on
  the same machine or in `[api] trusted_proxies`): then it is the last
  address in `X-Forwarded-For` that is not trusted. If all are trusted, it is
  the first one, a client in the proxies' own network. A text that is not an
  address ends the search, and the peer counts.
- `cors.rs` builds the layer of `tower-http` from `cors_origins`.
- `versions.rs` describes the only version, `v1`. Its OpenAPI document is the
  file `openapi.json`, embedded in the binary: change it together with an
  endpoint. `contract.rs` checks replies and errors against it, and
  `tools/clients` generates clients from it.
- `router` returns an error for an invalid limit, origin or proxy, so the server
  does not start with one.
- `main.rs` loads `gomoku.toml` once at the start and puts the `[api]`
  settings from the environment on top (`ApiSettings::with_env`). After Ctrl-C or SIGTERM
  it accepts no new connections and lets running requests finish; a second
  signal stops it at once. A client that never finishes sending its request
  also holds the server until the second signal.
- `Dockerfile` builds the image: a stage with the Rust toolchain, then Debian
  slim with the binary and `gomoku.toml` ([API.md](API.md#docker)).

### Check with the web frontend

The website's page is in [gomoku-web](https://github.com/dominik-skorka/gomoku-web).
[gomoku-deploy](https://github.com/dominik-skorka/gomoku-deploy) runs it with
this server and the Python one, each from a pinned commit, and checks them
together in its CI: the API against the document the page was built from, and
whole games in a browser. A local checkout can be checked there the same way
([DEVELOPMENT.md](DEVELOPMENT.md#check-with-the-website)).

## CI workflows

`.github/workflows/` holds three workflows (#48; see
[DEVELOPMENT.md](DEVELOPMENT.md#ci)): `ci.yml` (fmt, clippy, tests, docs, all
required; and the Docker image), `review.yml`
(`gomoku review` of the PR's `threat` against its base on engine pull
requests) and `match.yml` (review gate plus `gomoku match --fail-if-weaker`,
on the `match` label). The last two build the PR with `cargo build --release`
and the base through `rev=<base SHA>` ([engine workers](#engine-workers-match-review)),
whose cache directory is kept between runs with `actions/cache` keyed by the
base SHA, so an entry holds the shared `target/` and one engine. There is no
fallback to an older entry: `git archive` gives the exported files their
commit time, so cargo could take an older build in the shared `target/` as
fresh for a revision committed before that build. Both pass
`config=.github/gomoku-ci.toml` to every engine: a config without brain
aliases, so the engines play the `threat` type's defaults rather than the
repository `gomoku.toml`'s tuned alias (#59).

## Parity

Deterministic brains choose the same moves as Python. Golden fixtures
exported from Python by `tools/parity/export_fixtures.py` are replayed by the
tests of each crate; see [PARITY.md](PARITY.md) for the procedure and the
accepted differences.

## Property tests

`tests/properties.rs` in `gomoku-core`, `gomoku-brain` and `gomoku-api` checks
rules that hold for every input on inputs made by `proptest`: wins, cell
notation and recordings; threats of turned and mirrored boards,
`alphabeta_basic` against `negamax`, brain settings; bodies of `POST /v1/move`.
Where interesting cases are rare (boards with threats, requests that get a
move), the test counts them and fails when there are too few.

The seed is fixed in `.cargo/config.toml`, so every run tries the same cases,
here and in CI. To try others, or to repeat a failure found that way, set it to
a whole number (anything else is ignored):

```bash
PROPTEST_RNG_SEED=5 cargo test --workspace --locked --test properties
```

A failure prints the smallest failing input that `proptest` found. Keep that
input as an ordinary test next to the code that was wrong. `proptest` writes
no files of failing seeds.

## Decisions

- [ADR 0001](adr/0001-workspace-layout.md): workspace with three crates.
- [ADR 0002](adr/0002-parity-fixtures.md): parity fixtures exported from Python.
- [ADR 0003](adr/0003-brain-api.md): brains, evaluators and move generators (strategy part superseded by ADR 0005).
- [ADR 0004](adr/0004-cli-libraries.md): command-line parsing and terminal input.
- [ADR 0005](adr/0005-strategy-traits.md): `Evaluator` and `MoveGenerator` as traits (supersedes the strategy part of ADR 0003).
- [ADR 0006](adr/0006-search-board.md): `BoardView` / `SearchBoard` traits, `SearchState`, Zobrist keys and the transposition table.
- [ADR 0007](adr/0007-incremental-threats.md): the pattern map that keeps the threats of a search up to date.
- [ADR 0008](adr/0008-rest-api.md): the REST API server and how it runs searches.
- [ADR 0009](adr/0009-tic-tac-toe.md): tic-tac-toe, and which brain plays which game.
