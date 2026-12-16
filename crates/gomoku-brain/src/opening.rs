//! Board symmetries and the opening book of the `alphabeta` search.
//!
//! Port of `gomoku_brain/opening.py` at Python `57bead3`: the 8 symmetries
//! of the square board, removal of symmetric duplicates from a candidate
//! list, and the small built-in 15x15 opening book.

use std::sync::LazyLock;

use gomoku_core::{BoardView, Move, Stone};

/// One of the 8 symmetries of the square board (Python's transform index
/// `t`, in the same order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Symmetry {
    /// `t = 0`: `(r, c)`.
    Identity,
    /// `t = 1`, 90 degrees clockwise: `(c, m - r)`.
    Rotate90,
    /// `t = 2`: `(m - r, m - c)`.
    Rotate180,
    /// `t = 3`, 270 degrees clockwise: `(m - c, r)`.
    Rotate270,
    /// `t = 4`, columns flipped: `(r, m - c)`.
    FlipColumns,
    /// `t = 5`, rows flipped: `(m - r, c)`.
    FlipRows,
    /// `t = 6`, transpose: `(c, r)`.
    Transpose,
    /// `t = 7`, anti-diagonal: `(m - c, m - r)`.
    AntiTranspose,
}

impl Symmetry {
    /// All symmetries, in Python's index order.
    pub const ALL: [Self; 8] = [
        Self::Identity,
        Self::Rotate90,
        Self::Rotate180,
        Self::Rotate270,
        Self::FlipColumns,
        Self::FlipRows,
        Self::Transpose,
        Self::AntiTranspose,
    ];

    /// The symmetry that undoes this one (Python's `_INVERSE`).
    #[must_use]
    pub fn inverse(self) -> Self {
        match self {
            Self::Rotate90 => Self::Rotate270,
            Self::Rotate270 => Self::Rotate90,
            other => other,
        }
    }

    /// The image of `mv` on a board of side `size` (`m = size - 1` in the
    /// variant docs), or `None` when `mv` is off that board.
    ///
    /// # Examples
    ///
    /// ```
    /// use gomoku_brain::opening::Symmetry;
    /// use gomoku_core::Move;
    ///
    /// assert_eq!(Symmetry::Rotate90.apply(Move::new(0, 2), 15), Some(Move::new(2, 14)));
    /// assert_eq!(Symmetry::Identity.apply(Move::new(15, 0), 15), None);
    /// ```
    #[must_use]
    pub fn apply(self, mv: Move, size: usize) -> Option<Move> {
        let m = u8::try_from(size.checked_sub(1)?).ok()?;
        let (r, c) = (mv.row, mv.col);
        if r > m || c > m {
            return None;
        }
        let (row, col) = match self {
            Self::Identity => (r, c),
            Self::Rotate90 => (c, m - r),
            Self::Rotate180 => (m - r, m - c),
            Self::Rotate270 => (m - c, r),
            Self::FlipColumns => (r, m - c),
            Self::FlipRows => (m - r, c),
            Self::Transpose => (c, r),
            Self::AntiTranspose => (m - c, m - r),
        };
        Some(Move::new(row, col))
    }
}

/// A position as sorted `(stone, row, col)` triples, Python's book key.
type Stones = Vec<(Stone, u8, u8)>;

/// Stones of `board` as `(stone, row, col)`, sorted.
fn stones(board: &(impl BoardView + ?Sized)) -> Stones {
    let mut stones: Vec<_> = board
        .occupied()
        .into_iter()
        .filter_map(|mv| board.at(mv).map(|s| (s, mv.row, mv.col)))
        .collect();
    stones.sort_unstable();
    stones
}

/// `stones` mapped by `sym`, sorted; `None` if a stone falls off the board.
fn transformed(stones: &[(Stone, u8, u8)], size: usize, sym: Symmetry) -> Option<Stones> {
    let mut out = stones
        .iter()
        .map(|&(s, r, c)| {
            sym.apply(Move::new(r, c), size)
                .map(|mv| (s, mv.row, mv.col))
        })
        .collect::<Option<Vec<_>>>()?;
    out.sort_unstable();
    Some(out)
}

/// The symmetries that leave `board` unchanged, in index order; all 8 for
/// an empty board (Python's `_board_symmetry_group`).
#[must_use]
pub fn symmetry_group(board: &(impl BoardView + ?Sized)) -> Vec<Symmetry> {
    let stones = stones(board);
    Symmetry::ALL
        .into_iter()
        .filter(|&sym| transformed(&stones, board.size(), sym).as_deref() == Some(&stones[..]))
        .collect()
}

/// `candidates` without symmetry-equivalent moves: the first move of each
/// class under [`symmetry_group`] is kept, in candidate order (Python's
/// `deduplicate_by_symmetry`). Without a non-trivial symmetry the list is
/// returned unchanged.
///
/// # Examples
///
/// ```
/// use gomoku_brain::opening::deduplicate_by_symmetry;
/// use gomoku_core::{Board, Move};
///
/// let board = Board::new(5).unwrap();
/// let all = board.valid_moves();
/// // The six classes of cells of the empty 5x5 board.
/// let kept = deduplicate_by_symmetry(&board, &all);
/// let expected = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)].map(|(r, c)| Move::new(r, c));
/// assert_eq!(kept, expected);
/// ```
#[must_use]
pub fn deduplicate_by_symmetry(
    board: &(impl BoardView + ?Sized),
    candidates: &[Move],
) -> Vec<Move> {
    let group = symmetry_group(board);
    if group.len() <= 1 {
        return candidates.to_vec();
    }
    let size = board.size();
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for &mv in candidates {
        if seen.contains(&mv) {
            continue;
        }
        result.push(mv);
        seen.extend(group.iter().filter_map(|sym| sym.apply(mv, size)));
    }
    result
}

/// Canonical form of `stones`: the smallest sorted image over the 8
/// symmetries, and the first symmetry that gives it (Python's
/// `_canonicalize`, strict `<`).
fn canonicalize(stones: &[(Stone, u8, u8)], size: usize) -> Option<(Stones, Symmetry)> {
    let mut best: Option<(Stones, Symmetry)> = None;
    for sym in Symmetry::ALL {
        let key = transformed(stones, size, sym)?;
        if best.as_ref().is_none_or(|(best_key, _)| key < *best_key) {
            best = Some((key, sym));
        }
    }
    best
}

/// Side of the board the book covers.
const BOOK_SIZE: usize = 15;

/// Largest number of stones the book covers.
const BOOK_MAX_STONES: usize = 4;

/// The book as written in Python: stones `(stone, row, col)` and the move
/// to play, in the original frame.
/// A book line: stones `(stone, row, col)` and the move `(row, col)`.
type BookLine = (&'static [(Stone, u8, u8)], (u8, u8));

const BOOK_SOURCE: [BookLine; 3] = [
    // Move 2: Black at the centre, White plays diagonally next to it.
    (&[(Stone::Black, 7, 7)], (6, 6)),
    // Move 3: centre and diagonal, Black extends on the opposite side.
    (&[(Stone::Black, 7, 7), (Stone::White, 6, 6)], (8, 8)),
    // Move 3: centre and orthogonal neighbour, Black extends the other way.
    (&[(Stone::Black, 7, 7), (Stone::White, 6, 7)], (8, 7)),
];

/// The book in canonical form, built like Python's `_add_book`.
static BOOK: LazyLock<Vec<(Stones, Move)>> = LazyLock::new(|| {
    BOOK_SOURCE
        .iter()
        .filter_map(|&(stones, (row, col))| {
            let mut stones = stones.to_vec();
            stones.sort_unstable();
            let (key, sym) = canonicalize(&stones, BOOK_SIZE)?;
            Some((key, sym.apply(Move::new(row, col), BOOK_SIZE)?))
        })
        .collect()
});

/// The book move for `board`, or `None` (Python's `lookup_opening_book`).
///
/// The book covers 15x15 boards with at most 4 stones, under all 8
/// symmetries. Python's `stone` argument is not used by the lookup, so it
/// is left out here: the position alone decides. A book move on an
/// occupied cell gives `None`.
///
/// # Examples
///
/// ```
/// use gomoku_brain::opening::lookup_opening_book;
/// use gomoku_core::{Board, Move, Stone};
///
/// let board = Board::new(15).unwrap().place_stone(Move::new(7, 7), Stone::Black).unwrap();
/// assert_eq!(lookup_opening_book(&board), Some(Move::new(6, 6)));
/// assert_eq!(lookup_opening_book(&Board::new(15).unwrap()), None);
/// ```
#[must_use]
pub fn lookup_opening_book(board: &(impl BoardView + ?Sized)) -> Option<Move> {
    if board.size() != BOOK_SIZE || board.stone_count() > BOOK_MAX_STONES {
        return None;
    }
    let (key, sym) = canonicalize(&stones(board), BOOK_SIZE)?;
    let &(_, canon_move) = BOOK.iter().find(|(book_key, _)| *book_key == key)?;
    let mv = sym.inverse().apply(canon_move, BOOK_SIZE)?;
    (board.at(mv) == Some(Stone::Empty)).then_some(mv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gomoku_core::Board;

    fn board(size: usize, stones: &[(u8, u8, Stone)]) -> Board {
        stones
            .iter()
            .fold(Board::new(size).expect("valid size"), |b, &(r, c, s)| {
                b.place_stone(Move::new(r, c), s).expect("empty cell")
            })
    }

    #[test]
    fn transforms_match_python_formulas() {
        let mv = Move::new(2, 5);
        let images: Vec<_> = Symmetry::ALL
            .iter()
            .map(|sym| sym.apply(mv, 15).map(|m| (m.row, m.col)))
            .collect();
        assert_eq!(
            images,
            [
                (2, 5),
                (5, 12),
                (12, 9),
                (9, 2),
                (2, 9),
                (12, 5),
                (5, 2),
                (9, 12)
            ]
            .map(Some)
        );
    }

    #[test]
    fn inverses_undo_every_transform_on_odd_and_even_boards() {
        for size in [5, 6, 15] {
            let b = Board::new(size).expect("valid size");
            for mv in b.valid_moves() {
                for sym in Symmetry::ALL {
                    let image = sym.apply(mv, size).expect("on the board");
                    assert_eq!(sym.inverse().apply(image, size), Some(mv), "{sym:?} {mv:?}");
                }
            }
        }
    }

    #[test]
    fn off_board_cells_have_no_image() {
        assert_eq!(Symmetry::Rotate90.apply(Move::new(0, 15), 15), None);
        assert_eq!(Symmetry::Identity.apply(Move::new(0, 0), 0), None);
    }

    #[test]
    fn group_of_empty_and_asymmetric_boards() {
        assert_eq!(
            symmetry_group(&Board::new(15).expect("valid size")),
            Symmetry::ALL
        );
        let b = board(15, &[(0, 1, Stone::Black)]);
        assert_eq!(symmetry_group(&b), [Symmetry::Identity]);
        let b = board(15, &[(0, 0, Stone::Black)]);
        assert_eq!(
            symmetry_group(&b),
            [Symmetry::Identity, Symmetry::Transpose]
        );
    }

    #[test]
    fn colours_matter_for_symmetry() {
        let same = board(15, &[(7, 6, Stone::Black), (7, 8, Stone::Black)]);
        let mixed = board(15, &[(7, 6, Stone::Black), (7, 8, Stone::White)]);
        assert_eq!(symmetry_group(&same).len(), 4);
        assert_eq!(
            symmetry_group(&mixed),
            [Symmetry::Identity, Symmetry::FlipRows]
        );
    }

    #[test]
    fn deduplication_keeps_first_of_each_class() {
        let b = board(15, &[(7, 7, Stone::Black)]);
        let moves = [
            Move::new(6, 7),
            Move::new(6, 6),
            Move::new(7, 8),
            Move::new(8, 8),
            Move::new(5, 6),
        ];
        assert_eq!(
            deduplicate_by_symmetry(&b, &moves),
            [Move::new(6, 7), Move::new(6, 6), Move::new(5, 6)]
        );
        let asymmetric = board(15, &[(0, 1, Stone::Black)]);
        assert_eq!(deduplicate_by_symmetry(&asymmetric, &moves), moves);
    }

    #[test]
    fn book_answers_all_eight_images_of_each_entry() {
        for (stones, (row, col)) in BOOK_SOURCE {
            for sym in Symmetry::ALL {
                let image: Vec<_> = stones
                    .iter()
                    .map(|&(s, r, c)| {
                        let mv = sym.apply(Move::new(r, c), 15).expect("on the board");
                        (mv.row, mv.col, s)
                    })
                    .collect();
                let b = board(15, &image);
                let answer = lookup_opening_book(&b).expect("book position");
                // The answer is the image of the book move under a symmetry
                // of the position, so it is one of its images.
                let expected: Vec<_> = symmetry_group(&b)
                    .iter()
                    .filter_map(|g| {
                        sym.apply(Move::new(row, col), 15)
                            .and_then(|m| g.apply(m, 15))
                    })
                    .collect();
                assert!(
                    expected.contains(&answer),
                    "{sym:?}: {answer:?} not in {expected:?}"
                );
            }
        }
    }

    #[test]
    fn book_misses() {
        assert_eq!(
            lookup_opening_book(&board(15, &[(7, 7, Stone::White)])),
            None
        );
        assert_eq!(
            lookup_opening_book(&board(13, &[(6, 6, Stone::Black)])),
            None
        );
        assert_eq!(
            lookup_opening_book(&board(
                15,
                &[
                    (7, 7, Stone::Black),
                    (6, 6, Stone::White),
                    (0, 0, Stone::Black)
                ]
            )),
            None
        );
        assert_eq!(
            lookup_opening_book(&board(15, &[(6, 6, Stone::Black)])),
            None
        );
    }
}
