# ADR 0007: Incremental threats in the forced-win searches

- Status: Accepted (issue #67 and its plan, option A, accepted by Dominik on 2026-12-22); amended by #73 (plan option A, accepted on 2026-12-22), see [below](#amendment-the-map-in-searchstate-73)
- Issue: [#67](https://github.com/dominik-skorka/gomoku-rs/issues/67), part of [#70](https://github.com/dominik-skorka/gomoku-rs/issues/70)

## Context

The proof-number search (`pns.rs`) scanned the whole board for fives, fours
and threes at every node it expanded, although a move changes only the four
lines through it. With the `threat` settings of `gomoku.toml`, PNS took
77-99.9% of the instructions of the sampled decisions, most of them in these
scans.

What a stone on an empty cell makes on one line depends only on the four
cells on each side of it. Seen from one side, each of the eight is empty,
its own or blocked (an opponent's stone or the edge), so there are
3^8 = 6,561 cases.

The search makes and takes back a move for every child it links, but needs
the threats only at the node it expands.

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. A map of case numbers owned by the PNS search | Changes only when the selected path does; `SearchState` and the other searches are untouched | PNS updates the map next to `make` and `unmake` |
| B. The same map in `SearchState` | One place keeps it correct; every search could use it | Every `make` pays for it. In a prototype `alphabeta` executed 9.6% more instructions in `bench_depth3`, most of them to build the map and the table |
| C. Cached results, computed again for the lines through a move | No table | Walks the lines again after every move. Not prototyped |

## Decision

Option A.

- `PatternMap` (`pattern_map.rs`, private to the crate) keeps one case
  number per cell, side and line. A move changes at most 32 cells by a
  constant each; taking it back subtracts the same constant.
- A table of the 6,561 cases is filled once per process by
  `five_cells_through`, `three_defences` and `straight_three_defences`. They
  stay the only definition of the patterns.
- `collect_fours` and `collect_threes` (`threat_detect.rs`) order the results
  of both the full scans and the map. The private trait `ThreatSource`
  (`pns.rs`) lets the attack and defence lists be written once for both.
- The public functions of `pns.rs` and `threat_detect.rs` still scan the
  board and keep their signatures.

Full link-time optimization is not used: it saved 8% of the `pns_bench`
instructions before this change but 1% after it, and a full build of the
examples took 32 s instead of 19 s.

## Consequences

- Moves, search results, node counts and clock reads are unchanged; no
  fixture changed.
- Code that plays a move on the state of a running PNS must play it on the
  map too if threats are read afterwards.
- VCF and VCT still scan the board. They could use the map later (done in
  #73, below).

## Validation

- A seeded test compares every query of the map with the full scan after
  random moves and take-backs, on board sizes 5-25, for both sides, with and
  without split patterns, and checks that taking everything back restores
  the starting map.
- Debug builds, the parity tests included, compare the map with a freshly
  built one at the end of every search.
- Measured against `main` 906c0ad:

| | main | this change |
|---|---|---|
| `pns_bench`, callgrind instructions | 7.82 G | 2.80 G (-64%) |
| `threat_bench 20 1`, callgrind instructions | 16.13 G | 12.98 G (-20%) |
| `pns_bench`, 200,000 nodes on 15x15, best of 3 | 0.553 s | 0.251 s |
| 24 `threat` decisions with `gomoku.toml`, one run | 3.99 s | 1.47 s |
| `threat_bench 200 1` checksum | `8112d68ec46fe31d` | the same |

## Amendment: the map in `SearchState` (#73)

### Context

VCF, VCT and quiescence still scanned the board at every node. With the
`alphabeta` alias of `gomoku.toml`, which runs a VCF at quiescence leaves,
these scans took more than half of the instructions of the main search.
These searches play on one `SearchState`, one inside the other.

### Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. An optional map in `SearchState`, created on demand | `make` and `unmake` keep it right in one place; it survives from one VCF to the next | A state has two forms, with and without a map |
| B. A map in every `SearchState` | One form | Paid for by states that never look for threats |
| C. A map owned by `ThreatSearch` | `SearchState` unchanged | Built again for every VCF at a quiescence leaf; each caller updates it next to every move |

### Decision

Option A. It replaces "owned by the PNS search" in the decision above.

- `SearchState` answers for fives, fours and threes: from the map when it
  keeps one, else with the full scans (always for `Stone::Empty`). Equality
  of states ignores the map, which follows from the cells.
- The `alphabeta` main search creates the map when it starts. A VCF creates
  it at the first position that has a four to play, so a VCF that ends at
  its first position builds no map.
- PNS takes the map from the state, or a new one, and gives it back at the
  end. It lends it to the state while the root checks the defender's VCF.
  So no move updates two maps, and PNS still leaves out the moves it plays
  only to link a child.
- The 9.6% that ruled out option B of #67 no longer counts against it: only
  searches that use the map build it, and `quiesce` now reads it. The
  `alphabeta` part of `bench_depth3` executes 11% fewer instructions than on
  `main` (0.225 G against 0.254 G).
- `vct_defence_moves` looks for counter-fours with `FoursBefore` as before.

### Consequences

- Moves, results, node counts and clock reads are unchanged; no fixture
  changed.
- A state that has a map updates it with every move, also in searches that
  do not read it. Copies for parallel probes copy the map (16 bytes per
  cell, 3.6 kB on 15x15).
- New code that needs threats of a `SearchState` should ask the state.

### Validation

- Seeded tests compare VCF, VCT, `vct_defence_moves`,
  `classify_vcf_breakers` and `quiesce` on a state that always scans, one
  that gets the map on demand and one that starts with it: equal results,
  cache entries and clock reads, for both sides, on board sizes 5-25, with
  every switch of the threat space these searches read, and for `quiesce`
  with timeouts.
- Debug builds, the parity tests included, compare the map with a new one at
  the end of every VCF, VCT, PNS, breaker classification and main search,
  timeouts included.
- Callgrind instructions, `main` c7cc971 against this change; the
  checksums are equal:

| | main | this change |
|---|---|---|
| `alphabeta_bench 10 alias` (`[brains.alphabeta]`, main search) | 9.93 G | 4.72 G (-52%) |
| `alphabeta_bench 2 depth6` (the same at depth 6) | 32.87 G | 14.95 G (-55%) |
| `alphabeta_bench 20 defaults` (built-in settings) | 11.43 G | 9.49 G (-17%) |
| `threat_bench 20 1` | 13.17 G | 6.75 G (-49%) |
| `pns_bench` | 2.80 G | 2.80 G (0%) |
| 10 `[brains.threat]` decisions of recorded games, 120,000 PNS nodes, 1 thread | 8.45 G | 8.28 G (-2%) |

  `[brains.alphabeta]` had `depth = 4` and `qs_vcf_depth = 12` then; since
  #82 the plan `depth4` of `alphabeta_bench` runs those values, and `alias`
  runs the tuned ones. To repeat the `depth6` row (`qs_vcf_depth = 12`), use
  a revision before #82.
- `threat_bench 200 1` keeps the checksum `8112d68ec46fe31d` and takes 6.4 s
  instead of 9.1 s (two runs each).
