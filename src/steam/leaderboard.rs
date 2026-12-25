//! Leaderboards: [`Steam::leaderboard`] and the lists a game shows.

use std::sync::Arc;

use super::{Backend, FakeSteam, Real, Steam, lock, steamworks};

/// Which score is the best on a leaderboard, and what a score is
/// ([`Steam::leaderboard`]).
///
/// ```
/// let order = ponko::steam::ScoreOrder::Fastest; // a time trial
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScoreOrder {
    /// Points: the highest score is first.
    #[default]
    Highest,
    /// Points: the lowest score is first (strokes in golf).
    Lowest,
    /// A time in milliseconds: the shortest is first. Steam's own page
    /// shows the scores as times.
    Fastest,
}

impl ScoreOrder {
    /// Whether `a` is better than `b`.
    fn better(self, a: i32, b: i32) -> bool {
        match self {
            ScoreOrder::Highest => a > b,
            ScoreOrder::Lowest | ScoreOrder::Fastest => a < b,
        }
    }
}

/// One player's place on a [`Leaderboard`].
///
/// ```
/// use ponko::steam::{ScoreOrder, Steam};
/// let (steam, _) = Steam::fake();
/// let board = steam.leaderboard("wins", ScoreOrder::Highest);
/// board.submit(40, &[]);
/// board.top(10);
/// (0..3).for_each(|_| steam.update()); // Steam answers
/// let first = &board.top(10).unwrap()[0];
/// assert_eq!((first.rank, first.score, first.is_me), (1, 40, true));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LeaderboardEntry {
    /// The place on the whole board, 1 for the best score.
    pub rank: u32,
    /// The score.
    pub score: i32,
    /// The numbers the game submitted with it.
    pub details: Vec<i32>,
    /// The player's name; empty until Steam has it, some frames later for a
    /// stranger's.
    pub name: String,
    /// The player's Steam id.
    pub user: u64,
    /// Whether it is the player of this game.
    pub is_me: bool,
}

/// Entries of a [`Leaderboard`], best first: a slice of
/// [`LeaderboardEntry`]. A clone shares them, so asking each frame costs
/// nothing.
///
/// ```
/// let none = ponko::steam::LeaderboardScores::default();
/// assert!(none.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeaderboardScores(Arc<Vec<LeaderboardEntry>>);

impl std::ops::Deref for LeaderboardScores {
    type Target = [LeaderboardEntry];
    fn deref(&self) -> &[LeaderboardEntry] {
        &self.0
    }
}

impl<'a> IntoIterator for &'a LeaderboardScores {
    type Item = &'a LeaderboardEntry;
    type IntoIter = std::slice::Iter<'a, LeaderboardEntry>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// What became of a score ([`Leaderboard::take_result`]).
///
/// ```
/// use ponko::steam::{ScoreOrder, Steam};
/// let (steam, _) = Steam::fake();
/// let board = steam.leaderboard("wins", ScoreOrder::Highest);
/// board.submit(40, &[]);
/// (0..2).for_each(|_| steam.update());
/// let result = board.take_result().unwrap();
/// assert!(result.new_best);
/// assert_eq!(result.rank, Some(1));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LeaderboardResult {
    /// The score that was submitted.
    pub score: i32,
    /// Whether it beat the player's best, and is on the board now.
    pub new_best: bool,
    /// The player's place now, where Steam says it.
    pub rank: Option<u32>,
    /// The place before, `None` for the first score.
    pub previous_rank: Option<u32>,
}

/// Which entries of a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Top(u32),
    Around(u32),
    Friends,
}

/// What Steam answered about a board.
pub(super) enum Answer {
    /// The board is there (made if it was missing), or can't be.
    Found { board: usize, ok: bool },
    /// The score is in; `None`: refused.
    Submitted {
        board: usize,
        result: Option<LeaderboardResult>,
    },
    /// The entries; `None`: refused.
    Entries {
        board: usize,
        ask: Ask,
        entries: Option<Vec<LeaderboardEntry>>,
    },
    /// The name of a player in some list.
    Named { user: u64, name: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Finding,
    Found,
    Refused,
}

struct List {
    ask: Ask,
    shown: Option<LeaderboardScores>,
    /// Steam is to be asked, again after a new best.
    stale: bool,
    asked: bool,
}

pub(super) struct Board {
    name: String,
    order: ScoreOrder,
    state: State,
    /// Steam takes one score at a time: the best of those that wait.
    waiting: Option<(i32, Vec<i32>)>,
    sending: bool,
    result: Option<LeaderboardResult>,
    lists: Vec<List>,
}

impl Board {
    /// Asks Steam for what is to be asked now.
    fn go_on(&mut self, index: usize, backend: &dyn Backend) {
        if self.state != State::Found {
            return;
        }
        if !self.sending
            && let Some((score, details)) = self.waiting.take()
        {
            self.sending = true;
            backend.board_submit(index, score, &details);
        }
        for list in self.lists.iter_mut().filter(|l| l.stale && !l.asked) {
            (list.stale, list.asked) = (false, true);
            backend.board_entries(index, list.ask);
        }
    }

    /// Looks for a board that wasn't found once more.
    fn find_again(&mut self, index: usize, backend: &dyn Backend) {
        if self.state == State::Refused {
            self.state = State::Finding;
            backend.board_find(index, &self.name, self.order);
        }
    }
}

/// A Steam leaderboard ([`Steam::leaderboard`]): submit a score, show the
/// best ones, those around the player, and the friends'.
///
/// Steam answers later: a list is `None` until its answer has come in at a
/// [`Steam::update`], and is asked for again after a new best of the
/// player's. So a score screen calls these every frame and shows what is
/// there.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::steam::{ScoreOrder, Steam};
///
/// fn score_screen(ctx: &mut Ctx) {
///     let steam = ctx.world.resource::<Steam>().clone();
///     let daily = steam.leaderboard("daily-2026-12-23", ScoreOrder::Highest);
///     let mut at = vec2(20.0, 20.0);
///     for e in daily.around_me(5).iter().flatten() {
///         let line = format_args!("{}. {} {}", e.rank, e.name, e.score);
///         ctx.gfx.draw_text(line, at, 20.0, Color::WHITE);
///         at.y += 24.0;
///     }
/// }
/// # let (steam, _) = Steam::fake();
/// # Game::new("t", 64, 64).system(score_screen).run_headless_with(3, move |ctx| ctx.world.insert_resource(steam));
/// ```
#[derive(Clone, Debug)]
pub struct Leaderboard {
    steam: Steam,
    /// `None`: Steam is absent, or the name isn't one Steam takes.
    index: Option<usize>,
}

impl Steam {
    /// The leaderboard `name`, made on Steam's servers when it isn't there
    /// yet (a new one for each day, say). `order` says which score is best;
    /// a board that exists keeps its own. A name has 1 to 128 bytes.
    ///
    /// The same name gives the same board, so call it wherever it's needed.
    /// On an absent Steam the board takes no scores and has no entries.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// let board = steam.leaderboard("level 1", ScoreOrder::Fastest);
    /// assert!(board.submit(61_500, &[]));
    /// (0..2).for_each(|_| steam.update()); // once a frame
    /// assert_eq!(fake.leaderboard_score("level 1"), Some(61_500));
    /// ```
    #[must_use]
    pub fn leaderboard(&self, name: &str, order: ScoreOrder) -> Leaderboard {
        let index = self.backend().and_then(|backend| {
            let mut boards = lock(&self.inner.boards);
            if let Some(i) = boards.iter().position(|b| b.name == name) {
                return Some(i);
            }
            let named = (1..=128).contains(&name.len()) && !name.contains('\0');
            if !self.refused(named, "leaderboard", name) {
                return None;
            }
            boards.push(Board {
                name: name.into(),
                order,
                state: State::Finding,
                waiting: None,
                sending: false,
                result: None,
                lists: Vec::new(),
            });
            let index = boards.len() - 1;
            backend.board_find(index, name, order);
            Some(index)
        });
        Leaderboard {
            steam: self.clone(),
            index,
        }
    }

    /// Takes in what Steam said about the boards ([`Steam::update`]).
    pub(super) fn boards_answered(&self, answers: Vec<Answer>, backend: &dyn Backend) {
        let mut boards = lock(&self.inner.boards);
        for answer in answers {
            let index = match answer {
                Answer::Named { user, name } => {
                    for list in boards.iter_mut().flat_map(|b| &mut b.lists) {
                        let Some(shown) = &mut list.shown else { continue };
                        if shown.iter().any(|e| e.user == user) {
                            let entries = Arc::make_mut(&mut shown.0).iter_mut();
                            entries
                                .filter(|e| e.user == user)
                                .for_each(|e| e.name.clone_from(&name));
                        }
                    }
                    continue;
                }
                Answer::Found { board, .. } | Answer::Submitted { board, .. } | Answer::Entries { board, .. } => board,
            };
            let Some(board) = boards.get_mut(index) else { continue };
            match answer {
                Answer::Found { ok, .. } => {
                    board.state = if ok { State::Found } else { State::Refused };
                    if !ok {
                        self.say_once(
                            &format!("leaderboard {}", board.name),
                            &format!(
                                "ponko: Steam didn't give the leaderboard {:?}: is the player online?",
                                board.name
                            ),
                        );
                    }
                }
                Answer::Submitted { result, .. } => {
                    board.sending = false;
                    if result.is_none() {
                        self.say_once(
                            &format!("score {}", board.name),
                            &format!(
                                "ponko: Steam refused a score for the leaderboard {:?}: is the player online, and may \
                                 players write to it (\"Writes\" on the Steamworks site isn't \"Trusted\")?",
                                board.name
                            ),
                        );
                    }
                    if result.is_some_and(|r| r.new_best) {
                        board.lists.iter_mut().for_each(|l| l.stale = true);
                    }
                    board.result = result.or(board.result);
                }
                Answer::Entries { ask, entries, .. } => {
                    if let Some(list) = board.lists.iter_mut().find(|l| l.ask == ask) {
                        list.asked = false;
                        list.shown = entries.map(|e| LeaderboardScores(Arc::new(e))).or(list.shown.take());
                    }
                }
                Answer::Named { .. } => {}
            }
            board.go_on(index, backend);
        }
    }
}

impl Leaderboard {
    /// Runs `f` on the board; `None` without one.
    fn with<R>(&self, f: impl FnOnce(&mut Board, usize, &dyn Backend) -> R) -> Option<R> {
        let (index, backend) = (self.index?, self.steam.inner.backend.as_deref()?);
        lock(&self.steam.inner.boards)
            .get_mut(index)
            .map(|board| f(board, index, backend))
    }

    fn list(&self, ask: Ask) -> Option<LeaderboardScores> {
        self.with(|board, index, backend| {
            if let Some(list) = board.lists.iter().find(|l| l.ask == ask) {
                return list.shown.clone();
            }
            board.lists.push(List {
                ask,
                shown: None,
                stale: true,
                asked: false,
            });
            board.go_on(index, backend);
            None
        })?
    }

    /// Sends a score, with up to 64 numbers of the game's own that come
    /// back with it: a seed, the car, the time of each lap. Steam keeps the
    /// player's best. `true` when it is on its way;
    /// [`take_result`](Self::take_result) has what became of it. `false` on
    /// an absent Steam, and with more than 64 numbers.
    ///
    /// Submit when a run is over, not while it goes: Steam takes 10 scores
    /// in 10 minutes. The engine sends one at a time, and of those that
    /// wait only the best.
    ///
    /// The score comes from the player's machine, so it can be made up. For
    /// a board that must be right, set "Writes" to "Trusted" on the
    /// Steamworks site and send the scores from a server of yours; this
    /// call is then refused.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// let seed = 77;
    /// assert!(board.submit(1200, &[seed]));
    /// assert!(board.submit(900, &[seed])); // worse: the first one stays
    /// (0..4).for_each(|_| steam.update());
    /// assert_eq!(fake.leaderboard_score("daily"), Some(1200));
    /// ```
    pub fn submit(&self, score: i32, details: &[i32]) -> bool {
        if details.len() > 64 {
            self.steam.say_once(
                "score details",
                &format!(
                    "ponko: a leaderboard score takes at most 64 numbers, not {}: it is not sent",
                    details.len()
                ),
            );
            return false;
        }
        self.with(|board, index, backend| {
            if board
                .waiting
                .as_ref()
                .is_none_or(|(best, _)| board.order.better(score, *best))
            {
                board.waiting = Some((score, details.to_vec()));
            }
            board.find_again(index, backend);
            board.go_on(index, backend);
        })
        .is_some()
    }

    /// What became of the last score, once: `None` until Steam has
    /// answered. For "New best!" and the player's place.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, _) = Steam::fake();
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// board.submit(1200, &[]);
    /// assert_eq!(board.take_result(), None);
    /// (0..2).for_each(|_| steam.update());
    /// assert!(board.take_result().is_some_and(|r| r.new_best));
    /// assert_eq!(board.take_result(), None);
    /// ```
    #[must_use]
    pub fn take_result(&self) -> Option<LeaderboardResult> {
        self.with(|board, _, _| board.result.take())?
    }

    /// The best `count` entries: `None` until Steam has answered.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// fake.put_leaderboard_score("daily", "Ana", 300, false);
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// assert_eq!(board.top(10), None);
    /// (0..2).for_each(|_| steam.update());
    /// assert_eq!(board.top(10).unwrap()[0].name, "Ana");
    /// ```
    pub fn top(&self, count: u32) -> Option<LeaderboardScores> {
        self.list(Ask::Top(count.max(1)))
    }

    /// The player's entry, with `each_side` entries before it and after it
    /// (near an end of the board, more from the other side): `None` until
    /// Steam has answered, empty for a player who isn't on the board.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// (1..=9).for_each(|i| fake.put_leaderboard_score("daily", "someone", i * 100, false));
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// board.submit(450, &[]);
    /// (0..2).for_each(|_| steam.update());
    /// board.around_me(1);
    /// steam.update();
    /// let scores: Vec<_> = board.around_me(1).unwrap().iter().map(|e| e.score).collect();
    /// assert_eq!(scores, [500, 450, 400]);
    /// ```
    pub fn around_me(&self, each_side: u32) -> Option<LeaderboardScores> {
        self.list(Ask::Around(each_side))
    }

    /// The player and those of their friends who are on the board: `None`
    /// until Steam has answered.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// fake.put_leaderboard_score("daily", "a stranger", 900, false);
    /// fake.put_leaderboard_score("daily", "Ana", 300, true);
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// board.friends();
    /// (0..2).for_each(|_| steam.update());
    /// let friends = board.friends().unwrap();
    /// assert_eq!((friends.len(), friends[0].rank), (1, 2)); // second on the whole board
    /// ```
    pub fn friends(&self) -> Option<LeaderboardScores> {
        self.list(Ask::Friends)
    }

    /// Asks Steam again for the lists the game has shown, for the scores
    /// others made since: when the score screen opens, not every frame. The
    /// old ones stay until the new ones are there. Also looks once more for
    /// a board that wasn't found (the player was offline).
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// board.top(10);
    /// (0..2).for_each(|_| steam.update());
    /// fake.put_leaderboard_score("daily", "Ana", 300, false);
    /// board.refresh();
    /// steam.update();
    /// assert_eq!(board.top(10).unwrap().len(), 1);
    /// ```
    pub fn refresh(&self) {
        self.with(|board, index, backend| {
            board.lists.iter_mut().for_each(|l| l.stale = true);
            board.find_again(index, backend);
            board.go_on(index, backend);
        });
    }
}

// ---- the real Steam ---------------------------------------------------------------

/// Updates to wait for the name of a player Steam doesn't know yet.
const NAME_PATIENCE: u32 = 3600;

/// What the real Steam keeps for the boards.
#[derive(Default)]
pub(super) struct RealBoards {
    found: Arc<std::sync::Mutex<Vec<(usize, steamworks::Leaderboard)>>>,
    /// Players whose names were asked for, and for how many updates more
    /// they are looked for.
    nameless: Arc<std::sync::Mutex<Vec<(u64, u32)>>>,
}

/// A player's name, empty while Steam doesn't have it.
fn name_of(client: &steamworks::Client, user: u64) -> String {
    let name = client.friends().get_friend(steamworks::SteamId::from_raw(user)).name();
    if name == "[unknown]" { String::new() } else { name }
}

impl Real {
    fn board(&self, index: usize) -> Option<steamworks::Leaderboard> {
        lock(&self.boards.found)
            .iter()
            .find(|(i, _)| *i == index)
            .map(|(_, b)| b.clone())
    }

    /// The names that have come in since ([`Backend::pump`]).
    pub(super) fn look_for_names(&self) {
        let mut nameless = lock(&self.boards.nameless);
        if nameless.is_empty() {
            return;
        }
        let client = self.client.unstable_steamworks();
        nameless.retain_mut(|(user, patience)| {
            let name = name_of(client, *user);
            *patience -= 1;
            if name.is_empty() {
                return *patience > 0;
            }
            lock(&self.reports).boards.push(Answer::Named { user: *user, name });
            false
        });
    }

    pub(super) fn find_board(&self, board: usize, name: &str, order: ScoreOrder) {
        use steamworks::{LeaderboardDisplayType as Shown, LeaderboardSortMethod as Sort};
        let (sort, shown) = match order {
            ScoreOrder::Highest => (Sort::Descending, Shown::Numeric),
            ScoreOrder::Lowest => (Sort::Ascending, Shown::Numeric),
            ScoreOrder::Fastest => (Sort::Ascending, Shown::TimeMilliSeconds),
        };
        let (found, reports) = (self.boards.found.clone(), self.reports.clone());
        self.stats()
            .find_or_create_leaderboard(name, sort, shown, move |answer| {
                let there = answer.ok().flatten();
                let ok = there.is_some();
                lock(&found).extend(there.map(|b| (board, b)));
                lock(&reports).boards.push(Answer::Found { board, ok });
            });
    }

    pub(super) fn submit_score(&self, board: usize, score: i32, details: &[i32]) {
        let reports = self.reports.clone();
        let Some(there) = self.board(board) else {
            lock(&reports).boards.push(Answer::Submitted { board, result: None });
            return;
        };
        let best = steamworks::UploadScoreMethod::KeepBest;
        self.stats()
            .upload_leaderboard_score(&there, best, score, details, move |answer| {
                // Steam writes 0 for a place it doesn't have.
                let place = |rank: i32| u32::try_from(rank).ok().filter(|&r| r > 0);
                let result = answer.ok().flatten().map(|r| LeaderboardResult {
                    score: r.score,
                    new_best: r.was_changed,
                    rank: place(r.global_rank_new),
                    previous_rank: place(r.global_rank_previous),
                });
                lock(&reports).boards.push(Answer::Submitted { board, result });
            });
    }

    pub(super) fn ask_for_entries(&self, board: usize, ask: Ask) {
        use steamworks::LeaderboardDataRequest as Request;
        let reports = self.reports.clone();
        let Some(there) = self.board(board) else {
            lock(&reports).boards.push(Answer::Entries {
                board,
                ask,
                entries: None,
            });
            return;
        };
        // The crate hands these on as C ints.
        let (request, start, end) = match ask {
            Ask::Top(n) => (Request::Global, 1, n as usize),
            Ask::Around(n) => (Request::GlobalAroundUser, (-(n as isize)) as usize, n as usize),
            Ask::Friends => (Request::Friends, 0, 0),
        };
        let client = self.client.unstable_steamworks().clone();
        let nameless = self.boards.nameless.clone();
        let me = client.user().steam_id();
        self.stats()
            .download_leaderboard_entries(&there, request, start, end, 64, move |answer| {
                let entries = answer.ok().map(|entries| {
                    let entries = entries.into_iter().map(|e| {
                        let user = e.user.raw();
                        let name = name_of(&client, user);
                        if name.is_empty() {
                            client.friends().request_user_information(e.user, true);
                            lock(&nameless).push((user, NAME_PATIENCE));
                        }
                        LeaderboardEntry {
                            rank: u32::try_from(e.global_rank).unwrap_or(0),
                            score: e.score,
                            details: e.details,
                            name,
                            user,
                            is_me: e.user == me,
                        }
                    });
                    entries.collect()
                });
                lock(&reports).boards.push(Answer::Entries { board, ask, entries });
            });
    }
}

// ---- the fake ---------------------------------------------------------------------

/// The fake's boards.
#[derive(Default)]
pub(super) struct FakeBoards {
    /// Each with its entries, best first.
    boards: Vec<FakeBoard>,
    /// The names of the boards the game has.
    opened: Vec<(usize, String)>,
    down: bool,
    next_user: u64,
}

struct FakeBoard {
    name: String,
    /// The game's, once it opened the board.
    order: ScoreOrder,
    entries: Vec<(LeaderboardEntry, bool)>,
}

/// The fake's player.
const ME: u64 = 1;

impl FakeBoard {
    /// Puts an entry in its place: behind those as good.
    fn put(&mut self, entry: LeaderboardEntry, friend: bool) {
        self.entries.retain(|(e, _)| e.user != entry.user);
        self.entries.push((entry, friend));
        self.sort();
    }

    fn sort(&mut self) {
        match self.order {
            ScoreOrder::Highest => self.entries.sort_by_key(|(e, _)| std::cmp::Reverse(e.score)),
            ScoreOrder::Lowest | ScoreOrder::Fastest => self.entries.sort_by_key(|(e, _)| e.score),
        }
        for (rank, (e, _)) in (1..).zip(&mut self.entries) {
            e.rank = rank;
        }
    }

    fn mine(&self) -> Option<&LeaderboardEntry> {
        self.entries.iter().map(|(e, _)| e).find(|e| e.is_me)
    }
}

impl FakeBoards {
    fn named(&mut self, name: &str) -> &mut FakeBoard {
        let at = self.boards.iter().position(|b| b.name == name).unwrap_or_else(|| {
            self.boards.push(FakeBoard {
                name: name.into(),
                order: ScoreOrder::default(),
                entries: Vec::new(),
            });
            self.boards.len() - 1
        });
        &mut self.boards[at]
    }

    /// The board the game has as `index`, while the servers answer.
    fn opened(&mut self, index: usize) -> Option<&mut FakeBoard> {
        if self.down {
            return None;
        }
        let name = self.opened.iter().find(|(i, _)| *i == index)?.1.clone();
        Some(self.named(&name))
    }

    pub(super) fn find(&mut self, board: usize, name: &str, order: ScoreOrder) -> Answer {
        if !self.down {
            self.opened.push((board, name.into()));
            let there = self.named(name);
            there.order = order;
            there.sort();
        }
        Answer::Found { board, ok: !self.down }
    }

    pub(super) fn submit(&mut self, board: usize, score: i32, details: &[i32]) -> Answer {
        let result = self.opened(board).map(|there| {
            let before = there.mine().map(|e| (e.rank, e.score));
            let new_best = before.is_none_or(|(_, best)| there.order.better(score, best));
            if new_best {
                let entry = LeaderboardEntry {
                    rank: 0,
                    score,
                    details: details.to_vec(),
                    name: "You".into(),
                    user: ME,
                    is_me: true,
                };
                there.put(entry, true);
            }
            LeaderboardResult {
                score,
                new_best,
                rank: there.mine().map(|e| e.rank),
                previous_rank: before.map(|(rank, _)| rank),
            }
        });
        Answer::Submitted { board, result }
    }

    pub(super) fn entries(&mut self, board: usize, ask: Ask) -> Answer {
        let entries = self.opened(board).map(|there| {
            let all = there.entries.len();
            let (from, to) = match ask {
                Ask::Top(n) => (0, n as usize),
                Ask::Friends => (0, all),
                Ask::Around(n) => match there.mine() {
                    None => (0, 0),
                    Some(me) => {
                        let count = (2 * n as usize + 1).min(all);
                        let from = (me.rank as usize - 1).saturating_sub(n as usize).min(all - count);
                        (from, from + count)
                    }
                },
            };
            let shown = there.entries.iter().skip(from).take(to - from);
            shown
                .filter(|(_, friend)| *friend || ask != Ask::Friends)
                .map(|(e, _)| e.clone())
                .collect()
        });
        Answer::Entries { board, ask, entries }
    }
}

impl FakeSteam {
    /// Another player makes a score, on a board that is there or a new one:
    /// a friend of the player's, or a stranger. The game sees it when Steam
    /// is asked next ([`Leaderboard::refresh`]).
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// fake.put_leaderboard_score("level 1", "Ana", 61_500, true);
    /// let board = steam.leaderboard("level 1", ScoreOrder::Fastest);
    /// board.friends();
    /// (0..2).for_each(|_| steam.update());
    /// assert_eq!(board.friends().unwrap()[0].score, 61_500);
    /// ```
    pub fn put_leaderboard_score(&self, board: &str, player: &str, score: i32, friend: bool) {
        let mut s = self.state();
        s.boards.next_user += 1;
        let entry = LeaderboardEntry {
            rank: 0,
            score,
            details: Vec::new(),
            name: player.into(),
            user: ME + s.boards.next_user,
            is_me: false,
        };
        s.boards.named(board).put(entry, friend);
    }

    /// The player's score on the leaderboard `board`.
    ///
    /// ```
    /// assert_eq!(ponko::steam::Steam::fake().1.leaderboard_score("daily"), None);
    /// ```
    #[must_use]
    pub fn leaderboard_score(&self, board: &str) -> Option<i32> {
        self.state().boards.named(board).mine().map(|e| e.score)
    }

    /// The player is offline (`true`), or Steam's servers are down: boards
    /// aren't found, scores aren't taken and lists don't come.
    ///
    /// ```
    /// use ponko::steam::{ScoreOrder, Steam};
    /// let (steam, fake) = Steam::fake();
    /// fake.set_leaderboards_down(true);
    /// let board = steam.leaderboard("daily", ScoreOrder::Highest);
    /// board.top(10);
    /// (0..3).for_each(|_| steam.update());
    /// assert_eq!(board.top(10), None);
    /// ```
    pub fn set_leaderboards_down(&self, down: bool) {
        self.state().boards.down = down;
    }
}
