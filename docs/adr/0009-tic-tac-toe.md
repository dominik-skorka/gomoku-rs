# ADR 0009: Tic-tac-toe

- Status: Accepted (plan of [#162](https://github.com/dominik-skorka/gomoku-rs/issues/162), variant B, accepted by Dominik on 2027-01-02)
- Issues: [#162](https://github.com/dominik-skorka/gomoku-rs/issues/162), [#178](https://github.com/dominik-skorka/gomoku-rs/issues/178), [#179](https://github.com/dominik-skorka/gomoku-rs/issues/179)

## Context

The website gets a second game: 3x3, three in a row. Until now the smallest
board was 5x5, as in Python, and `POST /v1/move` did not say how many stones
win. Every brain looks for five in a row, whatever the rules of the game say:
the searches, the move ordering and the patterns of the evaluation have that
length built in.

## Alternatives

| Option | Pros | Cons |
|---|---|---|
| A. A solver in the page | One repository, no change of the API, plays without the server | The first engine outside this repository; the planned phone apps would need a copy |
| **B. A brain of its own here** | All engines in one place, for every client | The API has to say which game is played, and every other brain has to refuse it |
| C. General brains for any win length | Also 4x4 and others | Changes the evaluation, the patterns, the speed and the parity with Python for a game that a full search solves |

For the contract: the win length could be guessed from the board (3x3 means
three). A field says it, so that a request means the same to every reader, and
a later game needs no new rule.

## Decision

Option B.

- `MIN_BOARD_SIZE` is 3. `GameConfig` refuses, as before, a win length above
  the board.
- `BrainSpec::plays(GameConfig)` says whether a brain plays a game. Its `match`
  names every brain, so a new one has to answer.
- The brain `tictactoe` plays three in a row on 3x3, and nothing else; the
  other brains play five in a row. Its setting `strength` is `easy` (a random
  cell), `medium` (wins, else blocks, else random) or `hard` (the default: it
  searches the whole game, wins as soon as it can and never loses). Equally
  good moves are chosen at random. It is not called `level`, because saved games
  of the website keep the name of the difficulty level in `settings.level`.
- `POST /v1/move` has `win_length`, 5 if left out. A brain that does not play
  the game is refused with 422 `unsupported_game`, before the request waits for
  a place. `POST /v1/evaluate` scores five in a row only and has no such field.
- `gomoku play` makes the same check. `match` and `review` stay with five in a
  row.

## Consequences

- Requests without `win_length` are answered as before, except that a 3x3 or
  4x4 board is now `unsupported_game` and not `invalid_body`.
- In `gomoku play` a brain no longer plays a game whose `[game] win_length` is
  not 5. Before, it played on and looked for the wrong line.
- Python does not have this game; the differences are in
  [PARITY.md](../PARITY.md).

## Validation

Every brain is refused for other games in `crates/gomoku-api/tests/contract.rs`
and `crates/gomoku-cli/tests/play.rs`; the 8 lines and a draw are in
`crates/gomoku-core/tests/tic_tac_toe.rs`. The parity tests name each case in
which the smaller board changes the answer. The levels are checked over every
position of the game in `crates/gomoku-brain/tests/tictactoe.rs`.
