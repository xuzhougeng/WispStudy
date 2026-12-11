//! 小游戏: what the researcher on a conversation's box offers when it is double-clicked (`chat.rs`, `face_on_box`). A
//! menu of six games and 随便玩一个, a dialog that plays one, a timer that steps it. The rules are
//! `wisp_core::play`; everything here is drawn in cells as the researcher is, with no picture of its own, so the games
//! add their code to the package and nothing else.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::app::{Cmd, Modal, Workspace};
use crate::context::Nav;
use crate::i18n::t;
use crate::mascot::{Look, paint_face, paint_rect, whole_cell};
use crate::menus::MenuItem;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::play::{self, Dir, Game, Kind, Pairs, Shelf, State, Typos};

/// What a click or a key asks of the games.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// A game of the menu; `None` is 随便玩一个.
    Start(Option<Kind>),
    /// The same game anew.
    Again,
    /// 换一个: another of the six.
    Other,
    /// A card of Pairs, a page of Typos, a book of Shelf, clicked.
    Flip(usize),
    /// The board of Leap, clicked.
    Jump,
}

/// A game being played in its dialog (`Modal::Play`).
pub struct Playing {
    pub game: Game,
    /// Which game this is: the timer of an earlier one stops when it finds another.
    round: u64,
    best: Option<u32>,
    new_best: bool,
}

static ROUNDS: AtomicU64 = AtomicU64::new(0);

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |since| since.as_nanos() as u64)
}

/// A game's name, the key of its English.
pub(crate) fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Trail => "捡文献",
        Kind::Leap => "跳纸堆",
        Kind::Pairs => "翻牌配对",
        Kind::Catch => "接文献",
        Kind::Typos => "抓错字",
        Kind::Shelf => "排书架",
    }
}

/// The eight pictures of Pairs, seven cells by seven.
const PICTURES: [[&[u8; 7]; 7]; 8] = [
    // A page with a corner folded.
    [b"#####..", b"#...##.", b"#.##.##", b"#.....#", b"#.###.#", b"#.....#", b"#######"],
    // An open book.
    [b".......", b"##...##", b"#.#.#.#", b"#..#..#", b"#..#..#", b"#..#..#", b".##.##."],
    // A flask.
    [b"..###..", b"...#...", b"...#...", b"..#.#..", b".#...#.", b"#.###.#", b"#######"],
    // A mug.
    [b".......", b"#####..", b"#...###", b"#...#.#", b"#...###", b"#...#..", b"#####.."],
    // A magnifying glass.
    [b".###...", b"#...#..", b"#...#..", b"#...#..", b".###...", b"....##.", b".....##"],
    // A bulb.
    [b"..###..", b".#...#.", b".#...#.", b".#...#.", b"..#.#..", b"..###..", b"..###.."],
    // A pen.
    [b".....##", b"....###", b"...###.", b"..###..", b".###...", b"##.....", b"#......"],
    // A star.
    [b"...#...", b"...#...", b"#######", b".#####.", b"..###..", b".##.##.", b"##...##"],
];

/// Pixels of a cell of Trail, of Leap, of a picture of Pairs.
const TRAIL_CELL: f32 = 16.;
const LEAP_CELL: f32 = 3.;
const CARD: f32 = 64.;
const CARD_GAP: f32 = 8.;
const PICTURE_CELL: f32 = 6.;
const CATCH_CELL: f32 = 4.;
/// A page of Typos is eighteen units by twenty-two.
const PAGE_UNIT: f32 = 4.;
const PAGE_GAP: f32 = 8.;
const BOOK: f32 = 60.;
const BOOK_GAP: f32 = 6.;

impl Workspace {
    /// The menu of a double click on the researcher: 随便玩一个, then the six, each with its best beside it.
    pub(crate) fn games_menu(&self) -> (Vec<MenuItem>, Vec<usize>) {
        let mut items = vec![MenuItem { label: t("随便玩一个").into(), checked: false, note: None, cmd: Cmd::Play(Do::Start(None)) }];
        for kind in Kind::ALL {
            let note = self.settings.play_best.get(kind.key()).map(|best| best_words(kind, *best).into());
            items.push(MenuItem { label: t(name(kind)).into(), checked: false, note, cmd: Cmd::Play(Do::Start(Some(kind))) });
        }
        (items, vec![1])
    }

    pub(crate) fn play(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.playing().map(|playing| playing.game.kind());
        match what {
            Do::Start(kind) => self.start_game(kind.unwrap_or_else(|| play::pick(seed(), None)), window, cx),
            Do::Other => self.start_game(play::pick(seed(), now), window, cx),
            Do::Again => {
                if let Some(kind) = now { self.start_game(kind, window, cx) }
            }
            Do::Flip(card) => self.pick_cell(card, cx),
            Do::Jump => {
                if let Some(Game::Leap(leap)) = self.playing_mut().map(|playing| &mut playing.game) { leap.jump() }
                cx.notify();
            }
        }
    }

    /// `playstep:<n>` (`dev.rs`): n steps of the game on show, with Leap jumping in time.
    #[cfg(debug_assertions)]
    pub(crate) fn play_steps(&mut self, steps: usize, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        for _ in 0..steps {
            if let Game::Leap(leap) = &mut playing.game
                && leap.grounded()
                && leap.piles.iter().any(|pile| pile.x > play::RUNNER_X && pile.x - (play::RUNNER_X + play::RUNNER_W) < 14.)
            {
                leap.jump()
            }
            match &mut playing.game {
                Game::Trail(trail) if trail.state == State::Ready => trail.turn(Dir::Down),
                Game::Leap(leap) if leap.state == State::Ready => leap.jump(),
                Game::Typos(typos) if typos.state == State::Ready => typos.hit(typos.cursor),
                // Under the lowest paper that is not retracted.
                Game::Catch(catch) => match catch.sheets.iter().filter(|sheet| !sheet.retracted).max_by(|a, b| a.y.total_cmp(&b.y)).map(|sheet| sheet.column) {
                    Some(column) if column < catch.column => catch.shift(Dir::Left),
                    Some(column) if column > catch.column => catch.shift(Dir::Right),
                    _ if catch.state == State::Ready => catch.shift(Dir::Left),
                    _ => {}
                },
                _ => {}
            }
            playing.game.step();
        }
        if playing.game.state() == State::Over { self.game_over(cx) }
        cx.notify();
    }

    /// Whether a game's dialog is open: the keys 筛选 binds (1 to 3, the space bar) are let go on to `play_key` then.
    pub(crate) fn game_open(&self) -> bool {
        self.playing().is_some()
    }

    fn playing(&self) -> Option<&Playing> {
        match &self.modal {
            Some(Modal::Play(playing)) => Some(playing),
            _ => None,
        }
    }

    fn playing_mut(&mut self) -> Option<&mut Playing> {
        match &mut self.modal {
            Some(Modal::Play(playing)) => Some(playing),
            _ => None,
        }
    }

    fn start_game(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let round = ROUNDS.fetch_add(1, Ordering::Relaxed) + 1;
        let best = self.settings.play_best.get(kind.key()).copied();
        let game = Game::new(kind, seed());
        let moves = game.interval_ms().is_some();
        self.modal = Some(Modal::Play(Box::new(Playing { game, round, best, new_best: false })));
        // The keys are the window's, not the box's the face stood on.
        window.focus(&self.focus);
        if moves { self.play_clock(round, window, cx) }
        cx.notify();
    }

    /// The steps of a game that moves by itself, for as long as its dialog is open. While it waits for its first key,
    /// once it is over, and behind another window it is not stepped and not drawn.
    fn play_clock(&mut self, round: u64, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| loop {
            let wait = this.update(cx, |this, _| this.playing().filter(|playing| playing.round == round).and_then(|playing| playing.game.interval_ms())).ok().flatten();
            let Some(wait) = wait else { break };
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            if this.update_in(cx, |this, window, cx| this.play_tick(round, window.is_window_active(), cx)).is_err() { break }
        })
        .detach();
    }

    fn play_tick(&mut self, round: u64, active: bool, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut().filter(|playing| playing.round == round) else { return };
        // Behind another window it waits: a run of piles is not lost while the person looks elsewhere.
        if !active || playing.game.state() != State::On { return }
        playing.game.step();
        if playing.game.state() == State::Over { self.game_over(cx) }
        cx.notify();
    }

    /// A game ended: a best is kept in the settings.
    fn game_over(&mut self, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        let (kind, score) = (playing.game.kind(), playing.game.score());
        if !kind.beats(score, playing.best) { return }
        playing.best = Some(score);
        playing.new_best = true;
        self.settings.play_best.insert(kind.key().to_string(), score);
        self.save_settings(cx);
    }

    /// A cell of the board clicked, or chosen by the keys: a card turned, a typo fixed, a book slid.
    fn pick_cell(&mut self, cell: usize, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        match &mut playing.game {
            Game::Pairs(_) => return self.flip_card(cell, cx),
            Game::Typos(typos) => typos.hit(cell),
            Game::Shelf(shelf) => shelf.take(cell),
            _ => return,
        }
        if playing.game.state() == State::Over { self.game_over(cx) }
        cx.notify();
    }

    fn flip_card(&mut self, card: usize, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        let round = playing.round;
        let Game::Pairs(pairs) = &mut playing.game else { return };
        pairs.flip(card);
        let (missed, turns, over) = (pairs.missed(), pairs.turns, pairs.state == State::Over);
        if over { self.game_over(cx) }
        // Two that are no pair are looked at for a moment and turn back, unless another card is turned first.
        if missed {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(900)).await;
                this.update(cx, |this, cx| {
                    if let Some(Game::Pairs(pairs)) = this.playing_mut().filter(|playing| playing.round == round).map(|playing| &mut playing.game)
                        && pairs.turns == turns
                    {
                        pairs.settle();
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// The arrow keys and Enter while a game is open: they are the game's.
    pub(crate) fn play_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(playing) = self.playing_mut() else { return false };
        if nav == Nav::Open { self.play_enter(window, cx); return true }
        let dir = match nav {
            Nav::Up => Dir::Up,
            Nav::Down => Dir::Down,
            Nav::Left => Dir::Left,
            Nav::Right => Dir::Right,
            _ => return true,
        };
        match &mut playing.game {
            Game::Trail(trail) => trail.turn(dir),
            Game::Leap(leap) => {
                if dir == Dir::Up { leap.jump() }
            }
            Game::Pairs(pairs) => pairs.move_cursor(dir),
            Game::Catch(catch) => catch.shift(dir),
            Game::Typos(typos) => typos.move_cursor(dir),
            Game::Shelf(shelf) => {
                shelf.slide(dir);
                if shelf.state == State::Over { self.game_over(cx) }
            }
        }
        cx.notify();
        true
    }

    /// Enter, the space bar, the dialog's own Enter: the game's one action, or another round once it is over.
    pub(crate) fn play_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        if playing.game.state() == State::Over { return self.play(Do::Again, window, cx) }
        match &mut playing.game {
            Game::Trail(_) | Game::Catch(_) | Game::Shelf(_) => {}
            Game::Leap(leap) => leap.jump(),
            Game::Pairs(pairs) => {
                let card = pairs.cursor;
                return self.flip_card(card, cx);
            }
            Game::Typos(typos) => {
                let page = typos.cursor;
                return self.pick_cell(page, cx);
            }
        }
        cx.notify();
    }

    /// The space bar and 1 to 9 for the pages of Typos, heard by the window while a game is open. 筛选 binds the space
    /// bar and 1 to 3; its actions let them go on while a game is open (`screen_key`), so they come here.
    pub(crate) fn play_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playing) = self.playing() else { return };
        if event.keystroke.modifiers.modified() { return }
        let key = event.keystroke.key.as_str();
        if let (Game::Typos(_), Some(page)) = (&playing.game, key.parse::<usize>().ok().filter(|n| (1..=play::PAGES).contains(n))) {
            cx.stop_propagation();
            if !event.is_held { self.pick_cell(page - 1, cx) }
            return;
        }
        if key != "space" { return }
        cx.stop_propagation();
        if !event.is_held { self.play_enter(window, cx) }
    }

    pub(crate) fn render_play_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let playing = self.playing()?;
        let game = &playing.game;
        let kind = game.kind();
        let state = game.state();
        let score = game.score();
        let counted = match kind {
            Kind::Trail => tf!("捡到 {score} 篇", "{score} papers"),
            Kind::Leap => tf!("越过 {score} 堆", "{score} piles cleared"),
            Kind::Pairs => tf!("翻了 {score} 次", "{score} turns"),
            Kind::Catch => {
                // The miss that takes the last life ends the game: what is left to spare is one fewer.
                let left = match game { Game::Catch(catch) => catch.lives.saturating_sub(1), _ => 0 };
                tf!("接到 {score} 篇 · 还能漏 {left} 次", "{score} caught · {left} to spare")
            }
            Kind::Typos => {
                let left = match game { Game::Typos(typos) => typos.seconds_left(), _ => 0 };
                tf!("改了 {score} 处 · 还剩 {left} 秒", "{score} fixed · {left} s left")
            }
            Kind::Shelf => tf!("挪了 {score} 步", "{score} moves"),
        };
        let best = playing.best.map(|best| best_words(kind, best));
        let how = match kind {
            Kind::Trail => t("方向键转向，捡起文献；别撞墙，也别撞上自己。"),
            Kind::Leap => t("↑、空格、Enter 或点一下起跳，越过纸堆。"),
            Kind::Pairs => t("点牌翻开，或用方向键和空格；两张一样就留下。"),
            Kind::Catch => t("← → 移动，接住落下的文献；标红的是撤稿，别接。"),
            Kind::Typos => t("错字冒出来就点那一页，或按 1–9、方向键和空格；30 秒一局。"),
            Kind::Shelf => t("点空位同一行或同一列的书，或用方向键，把 1 到 15 按顺序排好。"),
        };
        let said = match (state, kind) {
            (State::Ready, Kind::Trail) => Some(t("按方向键开始").to_string()),
            (State::Ready, Kind::Leap) => Some(t("按 ↑ 或空格开始").to_string()),
            (State::Over, Kind::Pairs) => Some(t("都配上了！").to_string()),
            (State::Over, Kind::Trail) if matches!(game, Game::Trail(trail) if trail.body.len() as i32 == play::TRAIL_W * play::TRAIL_H) => Some(t("铺满了！").to_string()),
            (State::Over, Kind::Trail) => Some(t("撞上了").to_string()),
            (State::Over, Kind::Leap) => Some(t("绊倒了").to_string()),
            (State::Ready, Kind::Catch) => Some(t("按 ← 或 → 开始").to_string()),
            (State::Over, Kind::Catch) => Some(t("漏得太多了").to_string()),
            (State::Ready, Kind::Typos) => Some(t("按空格或点一页开始").to_string()),
            (State::Over, Kind::Typos) => Some(t("时间到").to_string()),
            (State::Over, Kind::Shelf) => Some(t("排好了！").to_string()),
            _ => None,
        };
        let said = said.map(|said| if state == State::Over { if playing.new_best { tf!("{said}　新纪录！空格再来一局", "{said} A new best! Space plays again") } else { tf!("{said}　空格再来一局", "{said} Space plays again") } } else { said });
        let board = match game {
            Game::Trail(trail) => trail_board(trail.clone()).into_any_element(),
            Game::Leap(leap) => {
                let leap = leap.clone();
                div()
                    .id("play-leap")
                    .w(px(play::LEAP_W * LEAP_CELL))
                    .h(px(play::LEAP_H * LEAP_CELL))
                    .rounded(px(8.))
                    .bg(Theme::bg_sunken())
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.play(Do::Jump, window, cx)))
                    .child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_leap(bounds, &leap, window)).size_full())
                    .into_any_element()
            }
            Game::Pairs(pairs) => self.pairs_board(pairs, cx).into_any_element(),
            Game::Catch(catch) => {
                let catch = catch.clone();
                div()
                    .w(px(play::CATCH_W * CATCH_CELL))
                    .h(px(play::CATCH_H * CATCH_CELL))
                    .rounded(px(8.))
                    .bg(Theme::bg_sunken())
                    .child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_catch(bounds, &catch, window)).size_full())
                    .into_any_element()
            }
            Game::Typos(typos) => self.typos_board(typos, cx).into_any_element(),
            Game::Shelf(shelf) => self.shelf_board(shelf, cx).into_any_element(),
        };
        let status = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .text_size(text_px(12.))
            .text_color(Theme::text_secondary())
            .child(div().font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(counted))
            .children(said.map(|said| div().min_w_0().truncate().text_color(if playing.new_best { Theme::success() } else { Theme::text_secondary() }).child(said)))
            .children(best.map(|best| div().flex_none().text_color(Theme::text_tertiary()).child(best)));
        Some(
            ui::dialog(480.)
                .child(ui::dialog_title(t(name(kind))))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .px(px(20.))
                        .py(px(8.))
                        .child(status)
                        .child(div().flex().justify_center().child(board))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(how)),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_between()
                        .gap(px(8.))
                        .px(px(20.))
                        .py(px(14.))
                        .child(ui::secondary_button("play-other", t("换一个")).on_click(self.on(Cmd::Play(Do::Other), cx)))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(ui::secondary_button("modal-cancel", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))
                                .child(ui::primary_button("play-again", t("再来一局")).on_click(self.on(Cmd::Play(Do::Again), cx))),
                        ),
                ),
        )
    }

    fn pairs_board(&self, pairs: &Pairs, cx: &mut Context<Self>) -> Div {
        let cards = (0..play::CARDS).map(|card| {
            let (shown, matched, at) = (pairs.shown(card), pairs.matched[card], pairs.cursor == card);
            let picture = pairs.cards[card] as usize;
            let face = div()
                .id(("play-card", card))
                .flex()
                .items_center()
                .justify_center()
                .size(px(CARD))
                .rounded(px(10.))
                .border_2()
                .border_color(if at { Theme::text() } else if shown && !matched { Theme::accent() } else { gpui::transparent_black() })
                .bg(if matched { Theme::bg_sunken() } else if shown { Theme::bg_body() } else { Theme::accent() })
                .when(!shown, |d| d.cursor_pointer().hover(|s| s.opacity(0.85)))
                .on_click(self.on(Cmd::Play(Do::Flip(card)), cx));
            let size = 7. * PICTURE_CELL;
            if shown {
                face.child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_picture(bounds, picture, if matched { Theme::text_tertiary() } else { Theme::accent() }, window)).size(px(size)))
            } else {
                // The back of a card: the researcher's lenses.
                face.child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_back(bounds, window)).size(px(size)))
            }
        });
        let width = play::PAIR_COLUMNS as f32 * CARD + (play::PAIR_COLUMNS - 1) as f32 * CARD_GAP;
        div().flex().flex_wrap().gap(px(CARD_GAP)).w(px(width)).children(cards)
    }

    /// Nine pages of a manuscript, three by three, each with its number for the keys.
    fn typos_board(&self, typos: &Typos, cx: &mut Context<Self>) -> Div {
        let (width, height) = (18. * PAGE_UNIT, 22. * PAGE_UNIT);
        let pages = (0..play::PAGES).map(|page| {
            let (typo, fixed, at) = (typos.typo[page].is_some(), typos.just_fixed(page), typos.cursor == page && typos.state != State::Over);
            div()
                .id(("play-page", page))
                .relative()
                .w(px(width))
                .h(px(height))
                .rounded(px(6.))
                .border_2()
                .border_color(if at { Theme::text() } else { Theme::line() })
                .bg(Theme::bg_body())
                .cursor_pointer()
                .when(!at, |d| d.hover(|s| s.border_color(Theme::line_strong())))
                // On the press, not the release: a typo is there for a second or so.
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| this.play(Do::Flip(page), window, cx)))
                .child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_page(bounds, page, typo, fixed, window)).size_full())
                .child(div().absolute().top(px(2.)).right(px(5.)).text_size(text_px(10.)).text_color(Theme::text_tertiary()).child((page + 1).to_string()))
        });
        let side = play::PAGE_COLUMNS as f32;
        div().flex().flex_wrap().gap(px(PAGE_GAP)).w(px(side * width + (side - 1.) * PAGE_GAP)).children(pages)
    }

    /// The shelf: four rows of four places on their boards, fifteen books and a gap.
    fn shelf_board(&self, shelf: &Shelf, cx: &mut Context<Self>) -> Div {
        let gap = shelf.gap();
        let over = shelf.state == State::Over;
        let side = play::SHELF_SIDE;
        let rows = (0..side).map(|row| {
            let books = (row * side..(row + 1) * side).map(|place| {
                let book = shelf.places[place];
                let slot = div().id(("play-book", place)).flex_none().size(px(BOOK));
                if book == 0 { return slot.rounded(px(4.)).bg(Theme::bg_sunken()) }
                // A book that can move: in the gap's row or column.
                let free = !over && (place / side == gap / side || place % side == gap % side);
                let (fill, ink) = if over { (Theme::success(), Theme::bg_body()) } else { (Theme::accent(), Theme::on_accent()) };
                let band = || div().h(px(3.)).mx(px(8.)).rounded(px(1.)).bg(ink.opacity(0.55));
                slot.flex()
                    .flex_col()
                    .justify_between()
                    .py(px(7.))
                    .rounded(px(4.))
                    .bg(fill)
                    .when(free, |d| d.cursor_pointer().hover(|s| s.opacity(0.85)))
                    .on_click(self.on(Cmd::Play(Do::Flip(place)), cx))
                    .child(band())
                    .child(div().flex().justify_center().text_size(text_px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(book.to_string()))
                    .child(band())
            });
            div().flex().gap(px(BOOK_GAP)).pb(px(3.)).border_b_3().border_color(Theme::line_strong()).children(books)
        });
        div().flex().flex_col().gap(px(BOOK_GAP)).children(rows)
    }
}

/// 最好 n: the most for four games, the fewest turns or moves for Pairs and Shelf.
fn best_words(kind: Kind, best: u32) -> String {
    match kind {
        Kind::Pairs => tf!("最少 {best} 次", "Best: {best} turns"),
        Kind::Shelf => tf!("最少 {best} 步", "Best: {best} moves"),
        _ => tf!("最好 {best}", "Best: {best}"),
    }
}

fn trail_board(trail: play::Trail) -> impl IntoElement {
    div()
        .w(px(play::TRAIL_W as f32 * TRAIL_CELL))
        .h(px(play::TRAIL_H as f32 * TRAIL_CELL))
        .rounded(px(8.))
        .bg(Theme::bg_sunken())
        .child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_trail(bounds, &trail, window)).size_full())
}

/// A cell of Trail is eight units of two pixels: a paper in it, or a piece of the trail with a unit of gap around it.
fn paint_trail(bounds: Bounds<Pixels>, trail: &play::Trail, window: &mut Window) {
    let unit = whole_cell(TRAIL_CELL / 8., window.scale_factor(), false);
    let at = |x: i32, y: i32| (x as f32 * 8., y as f32 * 8.);
    let origin = bounds.origin;
    let (px_, py_) = at(trail.paper.0, trail.paper.1);
    let (white, pupil) = sheet_colors();
    if trail.state != State::Over || trail.body.len() as i32 != play::TRAIL_W * play::TRAIL_H {
        paint_rect(origin, unit, px_ + 1.5, py_ + 1., 5., 6., Theme::line_strong(), window);
        paint_rect(origin, unit, px_ + 2., py_ + 1.5, 4., 5., white, window);
        for line in [2.5, 4., 5.5] { paint_rect(origin, unit, px_ + 2.5, py_ + line, if line > 5. { 2. } else { 3. }, 0.5, Theme::text_tertiary(), window) }
    }
    let body = if trail.state == State::Over { Theme::text_tertiary() } else { Theme::accent() };
    for &(x, y) in trail.body.iter().rev() {
        let (gx, gy) = at(x, y);
        paint_rect(origin, unit, gx + 0.5, gy + 0.5, 7., 7., body, window);
    }
    // The head looks where it goes: two lenses with a pupil each, turned that way.
    let (hx, hy) = at(trail.body[0].0, trail.body[0].1);
    let (lenses, look): ([(f32, f32); 2], (f32, f32)) = match trail.heading() {
        Dir::Right => ([(4.5, 1.5), (4.5, 4.5)], (1., 0.5)),
        Dir::Left => ([(1.5, 1.5), (1.5, 4.5)], (0., 0.5)),
        Dir::Up => ([(1.5, 1.5), (4.5, 1.5)], (0.5, 0.)),
        Dir::Down => ([(1.5, 4.5), (4.5, 4.5)], (0.5, 1.)),
    };
    for (lx, ly) in lenses {
        paint_rect(origin, unit, hx + lx, hy + ly, 2., 2., white, window);
        if trail.state == State::Over {
            paint_rect(origin, unit, hx + lx, hy + ly + 0.75, 2., 0.5, pupil, window);
        } else {
            paint_rect(origin, unit, hx + lx + look.0, hy + ly + look.1, 1., 1., pupil, window);
        }
    }
}

/// The desk, the piles on it and the researcher running along.
fn paint_leap(bounds: Bounds<Pixels>, leap: &play::Leap, window: &mut Window) {
    let cell = whole_cell(LEAP_CELL, window.scale_factor(), false);
    let origin = bounds.origin;
    let ground = play::LEAP_H - 3.;
    paint_rect(origin, cell, 0., ground, play::LEAP_W, 1., Theme::line_strong(), window);
    // Marks along the desk's edge, going by as it runs.
    let gone = leap.travelled % 18.;
    let mut x = -gone;
    while x < play::LEAP_W {
        if x >= 0. { paint_rect(origin, cell, x, ground + 1.5, 4., 0.5, Theme::line(), window) }
        x += 18.;
    }
    for pile in &leap.piles {
        let (left, width) = (pile.x.max(0.), (pile.x + pile.w).min(play::LEAP_W) - pile.x.max(0.));
        if width <= 0. { continue }
        let top = ground - pile.h;
        // Sheets: paper and its edge by turns, the one on top a little darker.
        let mut y = top;
        let mut sheet = 0;
        while y < ground {
            let color = if sheet == 0 { Theme::text_tertiary() } else if sheet % 2 == 1 { Theme::bg_body() } else { Theme::line_strong() };
            paint_rect(origin, cell, left, y, width, 1., color, window);
            y += 1.;
            sheet += 1;
        }
    }
    let face = whole_cell(LEAP_CELL, window.scale_factor(), false);
    let look = match leap.state {
        State::Over => Look::Down,
        _ if !leap.grounded() => Look::Air,
        State::Ready => Look::Run(true),
        State::On => Look::Run(leap.stride()),
    };
    let top = ground - play::RUNNER_H - leap.lift.round();
    let at = point(origin.x + px(play::RUNNER_X * face), origin.y + px(top * face));
    paint_face(at, face, look, window);
}

fn paint_picture(bounds: Bounds<Pixels>, picture: usize, color: Hsla, window: &mut Window) {
    let cell = whole_cell(PICTURE_CELL, window.scale_factor(), false);
    for (y, row) in PICTURES[picture].iter().enumerate() {
        for (x, glyph) in row.iter().enumerate() {
            if *glyph == b'#' { paint_rect(bounds.origin, cell, x as f32, y as f32, 1., 1., color, window) }
        }
    }
}

/// The back of a card: two lenses, as the researcher wears them, on the library's colour.
fn paint_back(bounds: Bounds<Pixels>, window: &mut Window) {
    let cell = whole_cell(PICTURE_CELL, window.scale_factor(), false);
    let lens = Theme::on_accent().opacity(0.85);
    for left in [0., 4.] {
        paint_rect(bounds.origin, cell, left, 2., 3., 3., lens, window);
        paint_rect(bounds.origin, cell, left + 1., 3., 1., 1., Theme::accent(), window);
    }
}

/// The lighter of paper and ink, as the white of the researcher's eye, and the other: on the board in either theme.
fn sheet_colors() -> (Hsla, Hsla) {
    if crate::theme::dark() { (Theme::text(), Theme::bg_body()) } else { (Theme::bg_body(), Theme::text()) }
}

/// The desk, the papers coming down and the researcher under them, looking up.
fn paint_catch(bounds: Bounds<Pixels>, catch: &play::Catch, window: &mut Window) {
    let cell = whole_cell(CATCH_CELL, window.scale_factor(), false);
    let origin = bounds.origin;
    paint_rect(origin, cell, 0., play::CATCH_FLOOR, play::CATCH_W, 1., Theme::line_strong(), window);
    let (white, _) = sheet_colors();
    for sheet in &catch.sheets {
        let (x, y) = (sheet.column as f32 * play::COLUMN_W + (play::COLUMN_W - play::SHEET_W) / 2., sheet.y);
        // Only what is on the board: a sheet coming in is drawn from the top edge down.
        let top = y.max(0.);
        let height = (y + play::SHEET_H - top).max(0.);
        if height <= 0. { continue }
        let edge = if sheet.retracted { Theme::danger() } else { Theme::line_strong() };
        paint_rect(origin, cell, x, top, play::SHEET_W, height, edge, window);
        let inner = (y + 0.5).max(0.);
        paint_rect(origin, cell, x + 0.5, inner, play::SHEET_W - 1., (y + play::SHEET_H - 0.5 - inner).max(0.), white, window);
        for (line, width) in [(2.5, 5.), (4.5, 5.), (6.5, 3.)] {
            if y + line >= 0. { paint_rect(origin, cell, x + 1.5, y + line, width, 0.75, Theme::text_tertiary(), window) }
        }
        // A retracted paper is crossed out from corner to corner.
        if sheet.retracted {
            for step in 0..8 {
                let (cx_, cy_) = (x + step as f32, y + 1. + step as f32 * 1.);
                if cy_ >= 0. { paint_rect(origin, cell, cx_, cy_, 1., 1., Theme::danger(), window) }
                let back = x + play::SHEET_W - 1. - step as f32;
                if cy_ >= 0. { paint_rect(origin, cell, back, cy_, 1., 1., Theme::danger(), window) }
            }
        }
    }
    let look = match (catch.state, catch.just()) {
        (State::Over, _) | (_, Some(false)) => Look::Down,
        (_, Some(true)) => Look::Air,
        _ => Look::Up,
    };
    let x = catch.column as f32 * play::COLUMN_W + (play::COLUMN_W - play::RUNNER_W) / 2.;
    paint_face(point(origin.x + px(x * cell), origin.y + px(play::CATCHER_TOP * cell)), cell, look, window);
}

/// A page of a manuscript: lines of words, one of them with a typo underlined in red, or the tick of one just fixed.
fn paint_page(bounds: Bounds<Pixels>, page: usize, typo: bool, fixed: bool, window: &mut Window) {
    let unit = whole_cell(PAGE_UNIT, window.scale_factor(), false);
    let origin = bounds.origin;
    // The lines' lengths differ from page to page, the same every time.
    let lengths = |line: usize| 8. + ((page * 7 + line * 5) % 6) as f32;
    let lines = [4., 7., 10., 13., 16.];
    for (n, y) in lines.iter().enumerate() {
        let width = if n == lines.len() - 1 { lengths(n) - 4. } else { lengths(n) };
        paint_rect(origin, unit, 2., *y, width, 1., Theme::line(), window);
    }
    if typo {
        // The word with the typo, on a line chosen by the page, and its wavy line under it.
        let y = lines[(page * 3 + 1) % 4];
        let x = 2. + (page % 3) as f32 * 2.;
        paint_rect(origin, unit, x, y, 5., 1., Theme::danger(), window);
        for step in 0..5 {
            paint_rect(origin, unit, x + step as f32, y + if step % 2 == 0 { 1.25 } else { 1.75 }, 1., 0.5, Theme::danger(), window);
        }
    }
    if fixed {
        for (x, y) in [(6., 11.), (7., 12.), (8., 13.), (9., 12.), (10., 11.), (11., 10.), (12., 9.)] {
            paint_rect(origin, unit, x, y, 1.25, 1.25, Theme::success(), window);
        }
    }
}
