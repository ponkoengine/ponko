//! Steam's leaderboards from C (Rust's `ponko::steam::Leaderboard`), on the
//! Steam of `ponko_steam_start`. A board is named in each call; Steam's
//! answers arrive in `ponko_steam_update`. Without Steam nothing is sent and
//! no scores come.
// Without `steam` the arguments go unread: every call does nothing.
#![cfg_attr(not(feature = "steam"), allow(unused_variables))]

use std::ffi::c_char;

#[cfg(feature = "steam")]
use crate::steam_services::steam_text;
use crate::{PonkoStatus, boundary, invalid};

/// Points: the highest score is first.
pub const PONKO_SCORE_HIGHEST: u32 = 0;
/// Points: the lowest score is first.
pub const PONKO_SCORE_LOWEST: u32 = 1;
/// A time in milliseconds: the shortest is first.
pub const PONKO_SCORE_FASTEST: u32 = 2;

/// The best `count` entries of a leaderboard.
pub const PONKO_SCORES_TOP: u32 = 0;
/// The player's entry and `count` on each side of it.
pub const PONKO_SCORES_AROUND_ME: u32 = 1;
/// The player and their friends; `count` is not read.
pub const PONKO_SCORES_FRIENDS: u32 = 2;

/// The numbers of the game's own a score can have with it.
pub const PONKO_SCORE_DETAILS: usize = 64;
/// The room for a player's name, with its NUL.
pub const PONKO_SCORE_NAME: usize = 128;

/// One player's place on a leaderboard
/// (`ponko_steam_leaderboard_scores`).
/// ```
/// assert_eq!(ponko_ffi::PonkoSteamScore::default().rank, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoSteamScore {
    /// The player's Steam id.
    pub user: u64,
    /// The place on the whole board, 1 for the best score.
    pub rank: u32,
    /// The score.
    pub score: i32,
    /// Whether it is the player of this game.
    pub is_me: bool,
    /// How many of `details` the game submitted with it.
    pub detail_count: u32,
    /// The numbers the game submitted with it.
    pub details: [i32; PONKO_SCORE_DETAILS],
    /// The player's name, NUL-terminated UTF-8; empty until Steam has it.
    pub name: [c_char; PONKO_SCORE_NAME],
}

impl Default for PonkoSteamScore {
    fn default() -> Self {
        Self {
            user: 0,
            rank: 0,
            score: 0,
            is_me: false,
            detail_count: 0,
            details: [0; PONKO_SCORE_DETAILS],
            name: [0; PONKO_SCORE_NAME],
        }
    }
}

/// What became of a score (`ponko_steam_leaderboard_result`).
/// ```
/// assert!(!ponko_ffi::PonkoSteamScoreResult::default().new_best);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoSteamScoreResult {
    /// The score that was submitted.
    pub score: i32,
    /// Whether it beat the player's best, and is on the board now.
    pub new_best: bool,
    /// The player's place now; 0 when Steam doesn't say it.
    pub rank: u32,
    /// The place before; 0 for the first score.
    pub previous_rank: u32,
}

#[cfg(feature = "steam")]
mod imp {
    use super::*;
    use ponko::steam::{Leaderboard, LeaderboardEntry, LeaderboardScores, ScoreOrder};

    /// The board of a call, or what is wrong with its arguments.
    pub(super) fn board(board: Option<&str>, order: u32) -> Result<Leaderboard, crate::Failure> {
        let name = board.ok_or_else(|| invalid("board is null or not UTF-8"))?;
        let order = match order {
            PONKO_SCORE_HIGHEST => ScoreOrder::Highest,
            PONKO_SCORE_LOWEST => ScoreOrder::Lowest,
            PONKO_SCORE_FASTEST => ScoreOrder::Fastest,
            _ => return Err(invalid("order is not a PONKO_SCORE_ constant")),
        };
        Ok(crate::steam_services::imp::steam().leaderboard(name, order))
    }

    pub(super) fn scores(board: &Leaderboard, which: u32, count: u32) -> Option<LeaderboardScores> {
        match which {
            PONKO_SCORES_TOP => board.top(count),
            PONKO_SCORES_AROUND_ME => board.around_me(count),
            _ => board.friends(),
        }
    }

    impl From<&LeaderboardEntry> for PonkoSteamScore {
        fn from(e: &LeaderboardEntry) -> Self {
            let mut out = Self {
                user: e.user,
                rank: e.rank,
                score: e.score,
                is_me: e.is_me,
                ..Self::default()
            };
            for (to, from) in out.details.iter_mut().zip(&e.details) {
                *to = *from;
                out.detail_count += 1;
            }
            // Whole characters only, with room for the NUL.
            let end = e.name.floor_char_boundary(PONKO_SCORE_NAME - 1);
            for (to, from) in out.name.iter_mut().zip(e.name[..end].bytes()) {
                *to = from as c_char;
            }
            out
        }
    }
}

/// Sends a score to the leaderboard `board`, with `detail_count` numbers of
/// the game's own (at most `PONKO_SCORE_DETAILS`) that come back with it.
/// The board is made when it isn't there; `order` is a `PONKO_SCORE_`
/// constant. Steam keeps the player's best. True when it is on its way: see
/// `ponko_steam_leaderboard_result`. Send one when a run is over: Steam
/// takes 10 in 10 minutes. False without Steam and for wrong arguments.
/// # Safety
/// `board` null or NUL-terminated; `details` readable for `detail_count`
/// numbers, or null with 0.
/// ```
/// use ponko_ffi::*;
/// let seed = [77];
/// let sent = unsafe { ponko_steam_leaderboard_submit(c"daily".as_ptr(), PONKO_SCORE_HIGHEST, 1200, seed.as_ptr(), 1) };
/// assert!(!sent); // no Steam here
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_steam_leaderboard_submit(
    board: *const c_char,
    order: u32,
    score: i32,
    details: *const i32,
    detail_count: usize,
) -> bool {
    if details.is_null() && detail_count != 0 {
        return false;
    }
    #[cfg(feature = "steam")]
    {
        // SAFETY: forwarded caller contract (checked non-null).
        let (board, details) = unsafe {
            let details = match detail_count {
                0 => &[],
                _ => std::slice::from_raw_parts(details, detail_count),
            };
            (steam_text(board), details)
        };
        imp::board(board, order).is_ok_and(|b| b.submit(score, details))
    }
    #[cfg(not(feature = "steam"))]
    {
        crate::steam_services::without_steam();
        false
    }
}

/// What became of the last score sent to `board`, once: true with `*out`
/// written when Steam has answered.
/// # Safety
/// `board` null or NUL-terminated; `out` null or writable.
/// ```
/// use ponko_ffi::*;
/// let mut result = PonkoSteamScoreResult::default();
/// assert!(!unsafe { ponko_steam_leaderboard_result(c"daily".as_ptr(), PONKO_SCORE_HIGHEST, &mut result) });
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_steam_leaderboard_result(
    board: *const c_char,
    order: u32,
    out: *mut PonkoSteamScoreResult,
) -> bool {
    if out.is_null() {
        return false;
    }
    #[cfg(feature = "steam")]
    {
        // SAFETY: forwarded caller contract.
        let board = imp::board(unsafe { steam_text(board) }, order);
        let Some(result) = board.ok().and_then(|b| b.take_result()) else {
            return false;
        };
        let result = PonkoSteamScoreResult {
            score: result.score,
            new_best: result.new_best,
            rank: result.rank.unwrap_or(0),
            previous_rank: result.previous_rank.unwrap_or(0),
        };
        // SAFETY: forwarded caller contract (checked non-null).
        unsafe { out.write(result) };
        true
    }
    #[cfg(not(feature = "steam"))]
    {
        crate::steam_services::without_steam();
        false
    }
}

/// Entries of `board`, best first: `which` is a `PONKO_SCORES_` constant,
/// `count` how many (for `PONKO_SCORES_AROUND_ME`, on each side). Call it
/// every frame of the score screen: `*out_ready` is false until Steam has
/// answered, and stays false without Steam. `*out_count` is how many
/// entries there are, of which `capacity` at most are written.
/// # Safety
/// `board` null or NUL-terminated; `scores` writable for `capacity` entries,
/// or null with 0; `out_count` and `out_ready` writable.
/// ```
/// use ponko_ffi::*;
/// let mut scores = [PonkoSteamScore::default(); 10];
/// let (mut count, mut ready) = (0, true);
/// let status = unsafe {
///     let (board, all) = (c"daily".as_ptr(), PONKO_SCORES_TOP);
///     ponko_steam_leaderboard_scores(board, PONKO_SCORE_HIGHEST, all, 10, scores.as_mut_ptr(), 10, &mut count, &mut ready)
/// };
/// assert_eq!((status, count, ready), (PonkoStatus::PONKO_OK, 0, false));
/// ```
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn ponko_steam_leaderboard_scores(
    board: *const c_char,
    order: u32,
    which: u32,
    count: u32,
    scores: *mut PonkoSteamScore,
    capacity: usize,
    out_count: *mut usize,
    out_ready: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        if out_count.is_null() || out_ready.is_null() || (scores.is_null() && capacity != 0) {
            return Err(invalid("output is null"));
        }
        // SAFETY: checked non-null.
        unsafe {
            out_count.write(0);
            out_ready.write(false);
        }
        if which > PONKO_SCORES_FRIENDS {
            return Err(invalid("which is not a PONKO_SCORES_ constant"));
        }
        #[cfg(feature = "steam")]
        {
            // SAFETY: forwarded caller contract.
            let board = imp::board(unsafe { steam_text(board) }, order)?;
            if let Some(entries) = imp::scores(&board, which, count) {
                for (i, entry) in entries.iter().take(capacity).enumerate() {
                    // SAFETY: `i` is below `capacity` (forwarded contract).
                    unsafe { scores.add(i).write(entry.into()) };
                }
                // SAFETY: checked non-null.
                unsafe {
                    out_count.write(entries.len());
                    out_ready.write(true);
                }
            }
        }
        #[cfg(not(feature = "steam"))]
        crate::steam_services::without_steam();
        Ok(())
    })
}

/// Asks Steam again for the lists of `board` the game has shown, for the
/// scores others made since: when the score screen opens, not every frame.
/// # Safety
/// `board` null or NUL-terminated.
/// ```
/// unsafe { ponko_ffi::ponko_steam_leaderboard_refresh(c"daily".as_ptr(), ponko_ffi::PONKO_SCORE_HIGHEST) };
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_steam_leaderboard_refresh(board: *const c_char, order: u32) {
    #[cfg(feature = "steam")]
    // SAFETY: forwarded caller contract.
    if let Ok(board) = imp::board(unsafe { steam_text(board) }, order) {
        board.refresh();
    }
    #[cfg(not(feature = "steam"))]
    crate::steam_services::without_steam();
}

#[cfg(all(test, feature = "steam"))]
mod tests {
    use super::*;

    #[test]
    fn a_score_goes_out_and_the_board_comes_back() {
        let (steam, fake) = ponko::steam::Steam::fake();
        crate::steam_services::imp::use_steam(steam);
        fake.put_leaderboard_score("daily", &"é".repeat(100), 900, true);
        let board = c"daily".as_ptr();
        let mut scores = [PonkoSteamScore::default(); 2];
        let (mut count, mut ready) = (9, true);
        let mut top = |scores: &mut [PonkoSteamScore]| unsafe {
            let (at, room) = (scores.as_mut_ptr(), scores.len());
            let order = PONKO_SCORE_HIGHEST;
            let ok =
                ponko_steam_leaderboard_scores(board, order, PONKO_SCORES_TOP, 10, at, room, &mut count, &mut ready);
            assert_eq!(ok, PonkoStatus::PONKO_OK);
            (count, ready)
        };
        unsafe {
            assert!(ponko_steam_leaderboard_submit(
                board,
                PONKO_SCORE_HIGHEST,
                1200,
                [7, 8].as_ptr(),
                2
            ));
            assert_eq!(top(&mut scores), (0, false), "Steam hasn't answered");
            (0..3).for_each(|_| crate::ponko_steam_update());
            assert_eq!(top(&mut scores), (2, true));
            assert_eq!(top(&mut scores[..1]), (2, true), "one written, two there");
            let mut result = PonkoSteamScoreResult::default();
            assert!(ponko_steam_leaderboard_result(board, PONKO_SCORE_HIGHEST, &mut result));
            assert_eq!((result.score, result.new_best, result.rank), (1200, true, 1));
            assert_eq!(result.previous_rank, 0);
            assert!(!ponko_steam_leaderboard_result(board, PONKO_SCORE_HIGHEST, &mut result));
        }
        let me = &scores[0];
        assert_eq!((me.rank, me.score, me.is_me, me.detail_count), (1, 1200, true, 2));
        assert_eq!(me.details[..3], [7, 8, 0]);
        // SAFETY: the name ends with a NUL inside the array.
        let name = unsafe { std::ffi::CStr::from_ptr(scores[1].name.as_ptr()) };
        assert_eq!(name.to_str(), Ok("é".repeat(63).as_str()), "cut between characters");
    }
}
