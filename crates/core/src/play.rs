//! Small games the researcher on a conversation's box offers when it is double-clicked (`src/play.rs` draws them).
//!
//! Six, each a few hundred bytes of rules and no picture of its own: they are drawn in the researcher's cells, so they
//! add nothing to the package but their code. `Trail` gathers papers into a growing trail, `Leap` jumps over piles of
//! paper coming along a desk, `Pairs` turns cards two at a time to find the eight pairs, `Catch` catches the papers
//! falling from above and lets the retracted ones fall, `Typos` fixes the typos that come up on nine pages before they
//! go again, `Shelf` slides fifteen books on a shelf of sixteen places into their order. A game is a state the window
//! steps (`step` on a timer, for the four that move by themselves) and tells what was pressed; nothing here knows of
//! time or keys.

use std::collections::VecDeque;

/// A small generator of numbers, so a game can be replayed from its seed in a test.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// xorshift64*.
    pub fn number(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number from 0 to `n - 1`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.number() % n.max(1) as u64) as usize
    }

    /// A number between `from` and `to`.
    pub fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.number() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Trail,
    Leap,
    Pairs,
    Catch,
    Typos,
    Shelf,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Trail, Kind::Leap, Kind::Pairs, Kind::Catch, Kind::Typos, Kind::Shelf];

    /// The key its best is kept under (`Settings::play_best`).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Trail => "trail",
            Kind::Leap => "leap",
            Kind::Pairs => "pairs",
            Kind::Catch => "catch",
            Kind::Typos => "typos",
            Kind::Shelf => "shelf",
        }
    }

    /// Pairs and Shelf count the turns or moves they took: fewer is better. The others count what was done.
    pub fn fewer_is_better(self) -> bool {
        matches!(self, Kind::Pairs | Kind::Shelf)
    }

    /// Whether `score` beats `best`, a game over.
    pub fn beats(self, score: u32, best: Option<u32>) -> bool {
        match best {
            None => self.fewer_is_better() || score > 0,
            Some(best) if self.fewer_is_better() => score < best,
            Some(best) => score > best,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Laid out, waiting for the first key.
    Ready,
    On,
    /// Lost, won (Pairs, Shelf, a full trail), or the time is up (Typos).
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    fn step(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
        }
    }

    fn back(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }
}

// ---- Trail: papers gathered into a trail that grows by each

pub const TRAIL_W: i32 = 22;
pub const TRAIL_H: i32 = 14;

#[derive(Clone, Debug)]
pub struct Trail {
    /// Its cells, the head first.
    pub body: VecDeque<(i32, i32)>,
    heading: Dir,
    /// Turns pressed and not yet taken, at most two: two keys within one step both count.
    turns: VecDeque<Dir>,
    pub paper: (i32, i32),
    pub score: u32,
    pub state: State,
    rng: Rng,
}

impl Trail {
    pub fn new(seed: u64) -> Trail {
        let y = TRAIL_H / 2;
        let mut trail = Trail { body: VecDeque::from([(5, y), (4, y), (3, y)]), heading: Dir::Right, turns: VecDeque::new(), paper: (0, 0), score: 0, state: State::Ready, rng: Rng::new(seed) };
        trail.lay_paper();
        trail
    }

    pub fn heading(&self) -> Dir {
        self.turns.front().copied().unwrap_or(self.heading)
    }

    /// A key: the way to go from the next step. Straight back into itself is no way; the first key starts the game.
    pub fn turn(&mut self, dir: Dir) {
        if self.state == State::Over { return }
        let last = self.turns.back().copied().unwrap_or(self.heading);
        if self.state == State::Ready { self.state = State::On }
        if dir == last || dir == last.back() || self.turns.len() >= 2 { return }
        self.turns.push_back(dir);
    }

    pub fn step(&mut self) {
        if self.state != State::On { return }
        if let Some(dir) = self.turns.pop_front() { self.heading = dir }
        let (x, y) = self.body[0];
        let (dx, dy) = self.heading.step();
        let next = (x + dx, y + dy);
        let eats = next == self.paper;
        // The tail moves out of the way in the same step, unless it grows.
        let body = if eats { self.body.len() } else { self.body.len() - 1 };
        if !(0..TRAIL_W).contains(&next.0) || !(0..TRAIL_H).contains(&next.1) || self.body.iter().take(body).any(|&cell| cell == next) {
            self.state = State::Over;
            return;
        }
        self.body.push_front(next);
        if eats {
            self.score += 1;
            self.lay_paper();
        } else {
            self.body.pop_back();
        }
    }

    /// A paper somewhere free; with none left the board is full, which ends the game.
    fn lay_paper(&mut self) {
        let free: Vec<(i32, i32)> = (0..TRAIL_H).flat_map(|y| (0..TRAIL_W).map(move |x| (x, y))).filter(|cell| !self.body.contains(cell)).collect();
        if free.is_empty() { self.state = State::Over; return }
        self.paper = free[self.rng.below(free.len())];
    }

    /// How long a step lasts: quicker with every paper, down to a floor.
    pub fn interval_ms(&self) -> u64 {
        150u64.saturating_sub(self.score as u64 * 4).max(70)
    }
}

// ---- Leap: piles of paper coming along the desk, jumped over

pub const LEAP_W: f32 = 144.;
pub const LEAP_H: f32 = 40.;
/// Where the runner stands, and its size: the face of `mascot.rs`, twelve cells by nine.
pub const RUNNER_X: f32 = 12.;
pub const RUNNER_W: f32 = 12.;
pub const RUNNER_H: f32 = 9.;
pub const LEAP_TICK_MS: u64 = 33;
const JUMP: f32 = 3.6;
const GRAVITY: f32 = 0.3;
const START_SPEED: f32 = 2.2;
const SPEED_UP: f32 = 0.0012;
const TOP_SPEED: f32 = 4.2;
/// Ticks in the air from a jump, a little more: the least gap is what it runs in them.
const AIR: f32 = 2. * JUMP / GRAVITY + 6.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pile {
    pub x: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub struct Leap {
    /// How high the runner's feet are over the desk, in cells.
    pub lift: f32,
    rise: f32,
    pub piles: Vec<Pile>,
    speed: f32,
    /// Until the next pile comes in at the right edge.
    until: f32,
    pub ticks: u32,
    /// How far the desk has gone by, in cells: the marks on it move by this.
    pub travelled: f32,
    pub score: u32,
    pub state: State,
    rng: Rng,
}

impl Leap {
    pub fn new(seed: u64) -> Leap {
        Leap { lift: 0., rise: 0., piles: vec![], speed: START_SPEED, until: 30., ticks: 0, travelled: 0., score: 0, state: State::Ready, rng: Rng::new(seed) }
    }

    pub fn grounded(&self) -> bool {
        self.lift <= 0. && self.rise <= 0.
    }

    /// A key or a click: up, if it is on the desk; the first starts the game.
    pub fn jump(&mut self) {
        if self.state == State::Over { return }
        self.state = State::On;
        if self.grounded() { self.rise = JUMP }
    }

    pub fn step(&mut self) {
        if self.state != State::On { return }
        self.ticks += 1;
        self.speed = (START_SPEED + self.ticks as f32 * SPEED_UP).min(TOP_SPEED);
        self.lift += self.rise;
        self.rise -= GRAVITY;
        if self.lift <= 0. {
            self.lift = 0.;
            self.rise = 0.;
        }
        let speed = self.speed;
        self.travelled += speed;
        for pile in &mut self.piles {
            let was = pile.x + pile.w;
            pile.x -= speed;
            if was >= RUNNER_X && pile.x + pile.w < RUNNER_X { self.score += 1 }
        }
        self.piles.retain(|pile| pile.x + pile.w > 0.);
        self.until -= speed;
        if self.until <= 0. {
            let pile = Pile { x: LEAP_W, w: self.rng.below(5) as f32 + 5., h: self.rng.below(9) as f32 + 6. };
            self.piles.push(pile);
            self.until = pile.w + speed * AIR + self.rng.between(0., 80.);
        }
        // A cell of grace on either side: a corner brushed is no fall.
        let (left, right) = (RUNNER_X + 1.5, RUNNER_X + RUNNER_W - 1.5);
        if self.piles.iter().any(|pile| pile.x < right && left < pile.x + pile.w && self.lift < pile.h - 0.5) { self.state = State::Over }
    }

    /// Which foot is down as it runs.
    pub fn stride(&self) -> bool {
        (self.ticks / 3).is_multiple_of(2)
    }
}

// ---- Pairs: sixteen cards, eight pictures twice

pub const PAIR_COLUMNS: usize = 4;
pub const CARDS: usize = 16;

#[derive(Clone, Debug)]
pub struct Pairs {
    /// The picture of each card, 0 to 7.
    pub cards: [u8; CARDS],
    pub matched: [bool; CARDS],
    /// The cards face up and not yet matched: one, or two that are not a pair until the next card is turned.
    pub up: Vec<usize>,
    pub turns: u32,
    /// The card the arrow keys are on.
    pub cursor: usize,
    pub state: State,
}

impl Pairs {
    pub fn new(seed: u64) -> Pairs {
        let mut rng = Rng::new(seed);
        let mut cards: [u8; CARDS] = std::array::from_fn(|i| (i / 2) as u8);
        for i in (1..CARDS).rev() { cards.swap(i, rng.below(i + 1)) }
        Pairs { cards, matched: [false; CARDS], up: vec![], turns: 0, cursor: 0, state: State::Ready }
    }

    pub fn shown(&self, card: usize) -> bool {
        self.matched[card] || self.up.contains(&card)
    }

    /// Two face up that are no pair, to be turned back.
    pub fn missed(&self) -> bool {
        self.up.len() == 2
    }

    /// Turn a card. A pair stays up; two that are not turn back when the next card is turned, or `settle` is called.
    pub fn flip(&mut self, card: usize) {
        if self.state == State::Over || card >= CARDS || self.shown(card) { return }
        self.state = State::On;
        self.cursor = card;
        if self.missed() { self.up.clear() }
        self.up.push(card);
        if let [a, b] = self.up[..] {
            self.turns += 1;
            if self.cards[a] == self.cards[b] {
                self.matched[a] = true;
                self.matched[b] = true;
                self.up.clear();
                if self.matched.iter().all(|&m| m) { self.state = State::Over }
            }
        }
    }

    pub fn settle(&mut self) {
        if self.missed() { self.up.clear() }
    }

    pub fn move_cursor(&mut self, dir: Dir) {
        self.cursor = moved(self.cursor, dir, PAIR_COLUMNS, CARDS / PAIR_COLUMNS);
    }
}

// ---- Catch: papers falling from above, caught; the retracted ones let fall

pub const CATCH_COLUMNS: i32 = 7;
/// A column is this many cells wide: the face, twelve, with a cell on either side.
pub const COLUMN_W: f32 = 14.;
pub const CATCH_W: f32 = COLUMN_W * CATCH_COLUMNS as f32;
pub const CATCH_H: f32 = 64.;
pub const SHEET_W: f32 = 8.;
pub const SHEET_H: f32 = 10.;
/// The desk's edge the researcher stands on, and where the top of its head is.
pub const CATCH_FLOOR: f32 = CATCH_H - 2.;
pub const CATCHER_TOP: f32 = CATCH_FLOOR - RUNNER_H;
pub const CATCH_TICK_MS: u64 = 33;
/// Papers that may be let fall, or retracted ones caught, before the game is over.
pub const LIVES: u32 = 3;
/// Ticks at least between two sheets: enough to cross half the desk between two that land.
const LEAST_GAP: f32 = 16.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub column: i32,
    /// The sheet's top, in cells from the board's.
    pub y: f32,
    /// Retracted: caught, it costs a life; let fall, nothing.
    pub retracted: bool,
}

#[derive(Clone, Debug)]
pub struct Catch {
    /// The column the researcher stands in.
    pub column: i32,
    pub sheets: Vec<Sheet>,
    /// Ticks until the next sheet comes in at the top.
    until: f32,
    /// Where the last one came in: the next is at most three columns from it.
    last: i32,
    pub ticks: u32,
    pub score: u32,
    pub lives: u32,
    /// The tick something was caught or let fall at, and whether all went well then: the face shows it for a moment.
    pub last_catch: Option<(u32, bool)>,
    pub state: State,
    rng: Rng,
}

impl Catch {
    pub fn new(seed: u64) -> Catch {
        let middle = CATCH_COLUMNS / 2;
        Catch { column: middle, sheets: vec![], until: 8., last: middle, ticks: 0, score: 0, lives: LIVES, last_catch: None, state: State::Ready, rng: Rng::new(seed) }
    }

    /// ← or →: a column over, as far as the desk goes; the first starts the game.
    pub fn shift(&mut self, dir: Dir) {
        if self.state == State::Over { return }
        let by = match dir {
            Dir::Left => -1,
            Dir::Right => 1,
            _ => return,
        };
        self.state = State::On;
        self.column = (self.column + by).clamp(0, CATCH_COLUMNS - 1);
    }

    /// How far a sheet falls in a tick: quicker with every paper caught, up to a ceiling.
    pub fn fall(&self) -> f32 {
        (0.55 + self.score as f32 * 0.03).min(1.5)
    }

    pub fn step(&mut self) {
        if self.state != State::On { return }
        self.ticks += 1;
        let fall = self.fall();
        let column = self.column;
        let (mut got, mut lost) = (0, 0);
        self.sheets.retain_mut(|sheet| {
            sheet.y += fall;
            let bottom = sheet.y + SHEET_H;
            // A paper is caught by stepping under it late too; a retracted one only when it comes down on the head.
            if sheet.column == column && bottom >= CATCHER_TOP && (!sheet.retracted || bottom - fall < CATCHER_TOP) {
                if sheet.retracted { lost += 1 } else { got += 1 }
                return false;
            }
            if bottom >= CATCH_FLOOR {
                if !sheet.retracted { lost += 1 }
                return false;
            }
            true
        });
        self.score += got;
        if got + lost > 0 { self.last_catch = Some((self.ticks, lost == 0)) }
        self.lives = self.lives.saturating_sub(lost);
        if self.lives == 0 {
            self.state = State::Over;
            return;
        }
        self.until -= 1.;
        if self.until <= 0. {
            let from = (self.last - 3).max(0);
            let to = (self.last + 3).min(CATCH_COLUMNS - 1);
            let column = from + self.rng.below((to - from + 1) as usize) as i32;
            // No retracted paper among the first few, then one in four.
            let retracted = self.score >= 3 && self.rng.below(4) == 0;
            self.sheets.push(Sheet { column, y: -SHEET_H, retracted });
            self.last = column;
            let least = (LEAST_GAP + 18. - self.score as f32 * 0.6).max(LEAST_GAP);
            self.until = least + self.rng.between(0., 20.);
        }
    }

    /// Whether the last catch went well, if it was a third of a second ago at most.
    pub fn just(&self) -> Option<bool> {
        self.last_catch.filter(|(tick, _)| self.ticks.saturating_sub(*tick) < 10).map(|(_, well)| well)
    }
}

// ---- Typos: typos come up on nine pages and go again; each fixed is a point

pub const PAGES: usize = 9;
pub const PAGE_COLUMNS: usize = 3;
pub const TYPOS_TICK_MS: u64 = 100;
/// Thirty seconds of ticks.
pub const ROUND_TICKS: u32 = 300;

#[derive(Clone, Debug)]
pub struct Typos {
    /// The tick a page's typo goes away at, if it has one.
    pub typo: [Option<u32>; PAGES],
    /// The tick a page's typo was fixed at: a tick mark shows for a moment.
    pub fixed: [Option<u32>; PAGES],
    pub ticks: u32,
    pub score: u32,
    /// Typos that went away unfixed.
    pub missed: u32,
    /// The page the arrow keys are on.
    pub cursor: usize,
    until: u32,
    pub state: State,
    rng: Rng,
}

impl Typos {
    pub fn new(seed: u64) -> Typos {
        Typos { typo: [None; PAGES], fixed: [None; PAGES], ticks: 0, score: 0, missed: 0, cursor: PAGES / 2, until: 3, state: State::Ready, rng: Rng::new(seed) }
    }

    pub fn seconds_left(&self) -> u32 {
        (ROUND_TICKS - self.ticks.min(ROUND_TICKS)).div_ceil(10)
    }

    /// A page clicked, its number pressed, or Space on the cursor's: its typo fixed if it has one. The first starts.
    pub fn hit(&mut self, page: usize) {
        if self.state == State::Over || page >= PAGES { return }
        self.state = State::On;
        self.cursor = page;
        if self.typo[page].take().is_some() {
            self.score += 1;
            self.fixed[page] = Some(self.ticks);
        }
    }

    pub fn move_cursor(&mut self, dir: Dir) {
        if self.state == State::Over { return }
        self.cursor = moved(self.cursor, dir, PAGE_COLUMNS, PAGES / PAGE_COLUMNS);
    }

    /// How long a typo stays: shorter as the round goes on.
    fn life(&self) -> u32 {
        16u32.saturating_sub(self.ticks / 40).max(8)
    }

    pub fn step(&mut self) {
        if self.state != State::On { return }
        self.ticks += 1;
        let now = self.ticks;
        for typo in &mut self.typo {
            if typo.is_some_and(|until| until <= now) {
                *typo = None;
                self.missed += 1;
            }
        }
        if self.ticks >= ROUND_TICKS {
            self.state = State::Over;
            return;
        }
        self.until = self.until.saturating_sub(1);
        let up = self.typo.iter().filter(|typo| typo.is_some()).count();
        if self.until == 0 && up < 3 {
            // A page with nothing on it, and not the one just fixed.
            let free: Vec<usize> = (0..PAGES).filter(|&page| self.typo[page].is_none() && self.fixed[page].is_none_or(|at| now - at > 3)).collect();
            if !free.is_empty() {
                let page = free[self.rng.below(free.len())];
                self.typo[page] = Some(now + self.life());
            }
            let (least, more) = if self.ticks < ROUND_TICKS / 2 { (4, 5) } else { (2, 4) };
            self.until = least + self.rng.below(more) as u32;
        }
    }

    /// Whether a page shows the mark of a typo just fixed.
    pub fn just_fixed(&self, page: usize) -> bool {
        self.fixed[page].is_some_and(|at| self.ticks - at < 4)
    }
}

// ---- Shelf: fifteen books on sixteen places, slid into their order

pub const SHELF_SIDE: usize = 4;
pub const PLACES: usize = SHELF_SIDE * SHELF_SIDE;

#[derive(Clone, Debug)]
pub struct Shelf {
    /// The book in each place, 1 to 15, and 0 for the empty one.
    pub places: [u8; PLACES],
    pub moves: u32,
    pub state: State,
}

impl Shelf {
    /// In order, then shuffled by moves a person could make, so it can always be put back.
    pub fn new(seed: u64) -> Shelf {
        let mut shelf = Shelf { places: std::array::from_fn(|i| ((i + 1) % PLACES) as u8), moves: 0, state: State::Ready };
        let mut rng = Rng::new(seed);
        let mut back = None;
        let mut shuffled = 0;
        while shuffled < 200 || shelf.in_place() > 4 {
            let dirs: Vec<Dir> = [Dir::Up, Dir::Down, Dir::Left, Dir::Right].into_iter().filter(|dir| Some(*dir) != back && shelf.can_slide(*dir)).collect();
            let dir = dirs[rng.below(dirs.len())];
            shelf.shift(dir);
            back = Some(dir.back());
            shuffled += 1;
        }
        shelf
    }

    pub fn gap(&self) -> usize {
        self.places.iter().position(|&book| book == 0).unwrap_or(0)
    }

    /// Whether the book in `place` is where it belongs.
    pub fn placed(&self, place: usize) -> bool {
        self.places[place] != 0 && self.places[place] as usize == place + 1
    }

    fn in_place(&self) -> usize {
        (0..PLACES).filter(|&place| self.placed(place)).count()
    }

    pub fn solved(&self) -> bool {
        self.in_place() == PLACES - 1
    }

    /// The place of the book that `dir` would move into the gap: the one on the other side of it.
    fn mover(&self, dir: Dir) -> Option<usize> {
        let gap = self.gap();
        let (x, y) = ((gap % SHELF_SIDE) as i32, (gap / SHELF_SIDE) as i32);
        let (dx, dy) = dir.step();
        let (x, y) = (x - dx, y - dy);
        let side = SHELF_SIDE as i32;
        ((0..side).contains(&x) && (0..side).contains(&y)).then(|| (y * side + x) as usize)
    }

    fn can_slide(&self, dir: Dir) -> bool {
        self.mover(dir).is_some()
    }

    /// Slides a book into the gap without counting it.
    fn shift(&mut self, dir: Dir) -> bool {
        let Some(from) = self.mover(dir) else { return false };
        let gap = self.gap();
        self.places.swap(from, gap);
        true
    }

    /// An arrow: the book beside the gap moves that way into it. The first move starts the game, the last ends it.
    pub fn slide(&mut self, dir: Dir) {
        if self.state == State::Over || !self.shift(dir) { return }
        self.moved_one();
    }

    /// A book clicked: if it is in the gap's row or column, it and the books between slide toward the gap, a move each.
    pub fn take(&mut self, place: usize) {
        if self.state == State::Over || place >= PLACES { return }
        let gap = self.gap();
        let (x, y, gx, gy) = (place % SHELF_SIDE, place / SHELF_SIDE, gap % SHELF_SIDE, gap / SHELF_SIDE);
        let (dir, count) = if y == gy && x != gx {
            (if x > gx { Dir::Left } else { Dir::Right }, x.abs_diff(gx))
        } else if x == gx && y != gy {
            (if y > gy { Dir::Up } else { Dir::Down }, y.abs_diff(gy))
        } else {
            return;
        };
        for _ in 0..count {
            self.shift(dir);
            self.moved_one();
        }
    }

    fn moved_one(&mut self) {
        self.moves += 1;
        self.state = if self.solved() { State::Over } else { State::On };
    }
}

/// A cursor moved on a grid of `columns` by `rows`, coming round at the edges.
fn moved(cursor: usize, dir: Dir, columns: usize, rows: usize) -> usize {
    let (dx, dy) = dir.step();
    let (x, y) = ((cursor % columns) as i32 + dx, (cursor / columns) as i32 + dy);
    let (x, y) = (x.rem_euclid(columns as i32), y.rem_euclid(rows as i32));
    y as usize * columns + x as usize
}

/// One of the six, being played.
#[derive(Clone, Debug)]
pub enum Game {
    Trail(Trail),
    Leap(Leap),
    Pairs(Pairs),
    Catch(Catch),
    Typos(Typos),
    Shelf(Shelf),
}

impl Game {
    pub fn new(kind: Kind, seed: u64) -> Game {
        match kind {
            Kind::Trail => Game::Trail(Trail::new(seed)),
            Kind::Leap => Game::Leap(Leap::new(seed)),
            Kind::Pairs => Game::Pairs(Pairs::new(seed)),
            Kind::Catch => Game::Catch(Catch::new(seed)),
            Kind::Typos => Game::Typos(Typos::new(seed)),
            Kind::Shelf => Game::Shelf(Shelf::new(seed)),
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Game::Trail(_) => Kind::Trail,
            Game::Leap(_) => Kind::Leap,
            Game::Pairs(_) => Kind::Pairs,
            Game::Catch(_) => Kind::Catch,
            Game::Typos(_) => Kind::Typos,
            Game::Shelf(_) => Kind::Shelf,
        }
    }

    pub fn state(&self) -> State {
        match self {
            Game::Trail(game) => game.state,
            Game::Leap(game) => game.state,
            Game::Pairs(game) => game.state,
            Game::Catch(game) => game.state,
            Game::Typos(game) => game.state,
            Game::Shelf(game) => game.state,
        }
    }

    /// What it counts: papers gathered, piles cleared, turns taken, papers caught, typos fixed, books moved.
    pub fn score(&self) -> u32 {
        match self {
            Game::Trail(game) => game.score,
            Game::Leap(game) => game.score,
            Game::Pairs(game) => game.turns,
            Game::Catch(game) => game.score,
            Game::Typos(game) => game.score,
            Game::Shelf(game) => game.moves,
        }
    }

    /// How long until the next step, for the four that move by themselves while on.
    pub fn interval_ms(&self) -> Option<u64> {
        match self {
            Game::Trail(game) => Some(game.interval_ms()),
            Game::Leap(_) => Some(LEAP_TICK_MS),
            Game::Catch(_) => Some(CATCH_TICK_MS),
            Game::Typos(_) => Some(TYPOS_TICK_MS),
            Game::Pairs(_) | Game::Shelf(_) => None,
        }
    }

    pub fn step(&mut self) {
        match self {
            Game::Trail(game) => game.step(),
            Game::Leap(game) => game.step(),
            Game::Catch(game) => game.step(),
            Game::Typos(game) => game.step(),
            Game::Pairs(_) | Game::Shelf(_) => {}
        }
    }
}

/// Another game than `not`, by `seed`; any of them with none.
pub fn pick(seed: u64, not: Option<Kind>) -> Kind {
    let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|kind| Some(*kind) != not).collect();
    kinds[Rng::new(seed).below(kinds.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_grows_by_a_paper_and_ends_at_a_wall() {
        let mut trail = Trail::new(7);
        trail.step();
        assert_eq!(trail.body[0], (5, TRAIL_H / 2), "it waits for the first key");
        // A paper right ahead of it.
        trail.paper = (6, TRAIL_H / 2);
        trail.turn(Dir::Left);
        assert_eq!(trail.state, State::On);
        trail.step();
        assert_eq!((trail.score, trail.body.len(), trail.body[0]), (1, 4, (6, TRAIL_H / 2)), "straight back is no way, and the paper made it longer");
        assert!(!trail.body.contains(&trail.paper));
        trail.paper = (0, 0);
        for _ in 0..TRAIL_W { trail.step() }
        assert_eq!(trail.state, State::Over);
        assert_eq!(trail.body[0].0, TRAIL_W - 1);
    }

    #[test]
    fn two_turns_in_one_step_both_count_and_it_runs_into_itself() {
        let mut trail = Trail::new(1);
        trail.paper = (0, 0);
        trail.body = VecDeque::from([(5, 5), (4, 5), (3, 5), (2, 5), (1, 5)]);
        trail.turn(Dir::Down);
        trail.turn(Dir::Left);
        trail.step();
        trail.step();
        assert_eq!(trail.body[0], (4, 6));
        trail.turn(Dir::Up);
        trail.step();
        assert_eq!(trail.state, State::Over, "up from (4, 6) is its own body");
        // Following its own tail is no collision: the tail moves on in the same step.
        let mut round = Trail::new(1);
        round.paper = (20, 0);
        round.body = VecDeque::from([(5, 5), (5, 6), (6, 6), (6, 5)]);
        round.heading = Dir::Right;
        round.state = State::On;
        round.step();
        assert_eq!((round.state, round.body[0]), (State::On, (6, 5)));
    }

    #[test]
    fn a_leap_clears_every_pile_and_standing_still_does_not() {
        let mut leap = Leap::new(3);
        leap.step();
        assert_eq!(leap.ticks, 0, "it waits for the first jump");
        leap.jump();
        let mut highest: f32 = 0.;
        // Jump whenever a pile is close and the runner is down: every pile is cleared.
        for _ in 0..3000 {
            if leap.grounded() && leap.piles.iter().any(|pile| pile.x > RUNNER_X && pile.x - (RUNNER_X + RUNNER_W) < 6. * leap.speed) { leap.jump() }
            leap.step();
            highest = highest.max(leap.lift);
            assert_ne!(leap.state, State::Over, "fell at tick {} with {:?}", leap.ticks, leap.piles);
        }
        assert!(leap.score > 20, "{}", leap.score);
        assert!(highest < LEAP_H - RUNNER_H, "the runner stays on the board: {highest}");
        let mut still = Leap::new(3);
        still.jump();
        while still.state == State::On && still.ticks < 2000 { still.step() }
        assert_eq!(still.state, State::Over);
    }

    #[test]
    fn piles_come_far_enough_apart_to_land_between() {
        let mut leap = Leap::new(11);
        leap.jump();
        for _ in 0..4000 {
            leap.lift = 0.;
            leap.rise = 0.;
            leap.state = State::On;
            leap.step();
            for pair in leap.piles.windows(2) { assert!(pair[1].x - (pair[0].x + pair[0].w) >= leap.speed * (AIR - 1.), "{pair:?}") }
        }
    }

    #[test]
    fn pairs_stay_up_and_misses_turn_back() {
        let mut pairs = Pairs::new(5);
        let mut counts = [0; 8];
        pairs.cards.iter().for_each(|&card| counts[card as usize] += 1);
        assert_eq!(counts, [2; 8]);
        let first = pairs.cards[0];
        let twin = (1..CARDS).find(|&i| pairs.cards[i] == first).unwrap();
        let other = (1..CARDS).find(|&i| pairs.cards[i] != first).unwrap();
        pairs.flip(0);
        pairs.flip(other);
        assert!(pairs.missed() && pairs.shown(other));
        pairs.flip(0);
        assert!(pairs.missed(), "a card face up is no turn");
        // The next card turns the two back.
        pairs.flip(twin);
        assert_eq!((pairs.up.clone(), pairs.turns), (vec![twin], 1));
        pairs.flip(0);
        assert!(pairs.matched[0] && pairs.matched[twin] && pairs.up.is_empty());
        assert_eq!(pairs.turns, 2);
        for card in 0..CARDS {
            if pairs.matched[card] { continue }
            let twin = (0..CARDS).find(|&i| i != card && pairs.cards[i] == pairs.cards[card]).unwrap();
            pairs.flip(card);
            pairs.flip(twin);
        }
        assert_eq!((pairs.state, pairs.turns), (State::Over, 9), "the miss and the seven other pairs");
        pairs.cursor = 0;
        pairs.move_cursor(Dir::Left);
        pairs.move_cursor(Dir::Up);
        assert_eq!(pairs.cursor, CARDS - 1);
    }

    #[test]
    fn a_catcher_that_follows_the_papers_keeps_its_lives_and_one_standing_still_does_not() {
        let mut catch = Catch::new(9);
        catch.step();
        assert_eq!(catch.ticks, 0, "it waits for the first key");
        catch.shift(Dir::Up);
        assert_eq!(catch.state, State::Ready, "only ← and → move it");
        catch.shift(Dir::Left);
        assert_eq!((catch.state, catch.column), (State::On, CATCH_COLUMNS / 2 - 1));
        let mut retracted = 0;
        for _ in 0..6000 {
            // Toward the lowest paper, never into a column a retracted one is about to come down in.
            let lowest = catch.sheets.iter().filter(|sheet| !sheet.retracted).max_by(|a, b| a.y.total_cmp(&b.y)).map(|sheet| sheet.column);
            let near = |column: i32| catch.sheets.iter().any(|sheet| sheet.retracted && sheet.column == column && (CATCHER_TOP - 6. * catch.fall()..CATCHER_TOP).contains(&(sheet.y + SHEET_H)));
            let mut way = lowest.map_or(0, |column| (column - catch.column).signum());
            if way != 0 && near(catch.column + way) { way = 0 }
            if way == 0 && near(catch.column) { way = if catch.column == 0 || near(catch.column - 1) { 1 } else { -1 } }
            match way {
                -1 => catch.shift(Dir::Left),
                1 => catch.shift(Dir::Right),
                _ => {}
            }
            retracted += catch.sheets.iter().filter(|sheet| sheet.retracted && sheet.y < 0.).count();
            catch.step();
            assert_eq!(catch.lives, LIVES, "lost a life at tick {} with {:?}", catch.ticks, catch.sheets);
        }
        assert!(catch.score > 60 && retracted > 0, "{} caught, {retracted}", catch.score);
        assert!((0..CATCH_COLUMNS).contains(&catch.column));
        let mut still = Catch::new(9);
        still.shift(Dir::Right);
        while still.state == State::On && still.ticks < 5000 { still.step() }
        assert_eq!((still.state, still.lives), (State::Over, 0));
        still.shift(Dir::Left);
        assert_eq!(still.column, CATCH_COLUMNS / 2 + 1, "over is over");
    }

    #[test]
    fn a_retracted_paper_caught_costs_a_life_and_one_let_fall_nothing() {
        let mut catch = Catch::new(2);
        catch.shift(Dir::Right);
        catch.until = 1000.;
        catch.sheets = vec![
            Sheet { column: catch.column, y: CATCHER_TOP - SHEET_H - 0.1, retracted: true },
            Sheet { column: 0, y: CATCH_FLOOR - SHEET_H - 0.1, retracted: true },
        ];
        catch.step();
        assert_eq!((catch.lives, catch.score, catch.sheets.len(), catch.just()), (LIVES - 1, 0, 0, Some(false)));
        catch.sheets = vec![Sheet { column: catch.column, y: CATCHER_TOP - SHEET_H - 0.1, retracted: false }];
        catch.step();
        assert_eq!((catch.lives, catch.score, catch.just()), (LIVES - 1, 1, Some(true)));
        for _ in 0..10 { catch.step() }
        assert_eq!(catch.just(), None);
    }

    #[test]
    fn typos_fixed_count_and_the_round_ends_at_thirty_seconds() {
        let mut typos = Typos::new(4);
        typos.step();
        assert_eq!(typos.ticks, 0, "it waits for the first key");
        typos.hit(0);
        assert_eq!((typos.state, typos.score), (State::On, 0), "a page with no typo is no point");
        let mut came = 0;
        let mut most = 0;
        while typos.state == State::On {
            typos.step();
            most = most.max(typos.typo.iter().flatten().count());
            for page in 0..PAGES {
                if typos.typo[page].is_some() {
                    came += 1;
                    typos.hit(page);
                    assert!(typos.just_fixed(page));
                }
            }
        }
        assert_eq!((typos.ticks, typos.seconds_left(), typos.missed), (ROUND_TICKS, 0, 0));
        assert!(typos.score == came && came > 40, "{came}");
        assert!(most <= 3);
        typos.hit(1);
        assert_eq!(typos.score, came, "over is over");
        let mut idle = Typos::new(4);
        idle.hit(0);
        while idle.state == State::On { idle.step() }
        assert!(idle.score == 0 && idle.missed > 20, "{}", idle.missed);
        let mut cursor = Typos::new(1);
        cursor.cursor = 0;
        cursor.move_cursor(Dir::Up);
        cursor.move_cursor(Dir::Left);
        assert_eq!(cursor.cursor, PAGES - 1);
    }

    #[test]
    fn books_slide_into_the_gap_and_the_shelf_in_order_ends_the_game() {
        for seed in 0..20 {
            let shelf = Shelf::new(seed);
            let mut books = shelf.places;
            books.sort();
            assert_eq!(books, std::array::from_fn(|i| i as u8));
            assert!(!shelf.solved() && shelf.state == State::Ready && shelf.moves == 0);
        }
        // One book from its order: the gap in the last place but one.
        let mut shelf = Shelf { places: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 0, 15], moves: 0, state: State::Ready };
        shelf.slide(Dir::Right);
        assert_eq!((shelf.places[14], shelf.moves, shelf.state), (14, 1, State::On), "→ moves the book on the gap's left");
        shelf.slide(Dir::Down);
        assert_eq!((shelf.places[13], shelf.gap(), shelf.moves), (10, 9, 2), "↓ moves the book above it");
        shelf.take(0);
        assert_eq!(shelf.moves, 2, "a book in neither its row nor its column stays");
        shelf.take(1);
        assert_eq!((shelf.places[1], shelf.places[5], shelf.gap(), shelf.moves), (0, 2, 1, 4), "the books between come along");
        for place in [5, 9, 13, 14, 15] { shelf.take(place) }
        assert_eq!((shelf.gap(), shelf.state, shelf.moves), (15, State::Over, 9));
        assert!(shelf.solved() && (0..15).all(|place| shelf.placed(place)));
        shelf.slide(Dir::Right);
        assert_eq!(shelf.moves, 9, "over is over");
    }

    #[test]
    fn a_best_is_more_or_fewer_by_the_game() {
        assert!(Kind::Trail.beats(3, Some(2)) && !Kind::Trail.beats(2, Some(2)) && !Kind::Trail.beats(0, None));
        assert!(Kind::Pairs.beats(9, Some(12)) && !Kind::Pairs.beats(12, Some(9)) && Kind::Pairs.beats(20, None));
        assert!(Kind::Shelf.beats(80, Some(120)) && !Kind::Catch.beats(0, None) && Kind::Typos.beats(1, None));
        let keys: std::collections::HashSet<&str> = Kind::ALL.iter().map(|kind| kind.key()).collect();
        assert_eq!(keys.len(), Kind::ALL.len());
        for seed in 0..50 { assert_ne!(pick(seed, Some(Kind::Leap)), Kind::Leap) }
        assert!(Kind::ALL.iter().all(|kind| (0..50).any(|seed| pick(seed, None) == *kind)));
    }
}
