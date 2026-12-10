//! What the window shows.

use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
use fellowship_focus::{button, text_input};
use fellowship_theme::fonts::{self, px};
use iced::widget::{center, column, container, mouse_area, opaque, pin, responsive, row, scrollable, space, stack, text};
use iced::{Alignment, Color, Element, Length, Padding, Point, Size};
use reckoning_common::{Event, Scope, clock};

use crate::board::Board;
use crate::editor::{self, Edit, picker, press};
use crate::{DIALOG, Dialog, Doing, HOURS, Message, Reckoning, SEARCH, View, dates, style};

type Piece<'a> = Element<'a, Message>;

/// The sidebar's width, the bar above the page, an hour's height.
fn side() -> f32 {
    px(256.0)
}
fn top() -> f32 {
    px(74.0)
}
pub fn hour() -> f32 {
    px(48.0)
}

const NONE: text::Wrapping = text::Wrapping::None;

pub fn view(app: &Reckoning) -> Piece<'_> {
    let rule = || container(space()).width(1).height(Length::Fill).style(style::line);
    let base = container(row![sidebar(app), rule(), page(app)]).width(Length::Fill).height(Length::Fill).style(style::page);
    let front: Option<Piece<'_>> = match &app.dialog {
        Dialog::None => None,
        Dialog::Info { event, at, .. } => Some(info(app, event, *at)),
        _ => Some(dialog(app)),
    };
    stack![base].push(front).into()
}

// ---- The sidebar

fn sidebar(app: &Reckoning) -> Piece<'_> {
    let p = style::colours();
    let new = button(container(text("New event").size(px(16.0)).font(style::strong(fonts::interface()))).center_x(Length::Fill))
        .width(Length::Fill)
        .padding([9, 18])
        .style(style::filled)
        .radius(9.0)
        .on_press_maybe((!app.calendars.is_empty()).then_some(Message::NewHere));
    let mut list = column![container(text("Calendars").size(px(13.0)).style(style::muted)).padding(Padding { left: 8.0, bottom: 4.0, ..Padding::ZERO })];
    for calendar in &app.calendars {
        let on = !app.hidden.contains(&calendar.id);
        let ink = style::ink(calendar.colour.as_deref());
        let tick: Piece<'_> = if on { style::icon("check", 13.0, style::c(p.bg)) } else { space().into() };
        let face = row![
            container(tick).center(20).style(style::tick_box(ink, on)),
            container(text(&calendar.name).size(px(16.0)).wrapping(NONE)).width(Length::Fill).clip(true),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        list = list.push(
            row![
                button(face).width(Length::Fill).padding([6, 8]).style(style::plain).on_press(Message::Toggle(calendar.id.clone())),
                button(style::icon("edit", 16.0, style::c(p.muted))).padding(8).style(style::plain).on_press(Message::AskCalendar(Some(calendar.clone()))),
            ]
            .align_y(Alignment::Center),
        );
    }
    let extra = |name: &'static str, words: &'static str, to: Message| {
        button(row![style::icon(name, 20.0, style::c(p.muted)), text(words).size(px(16.0))].spacing(12).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([7, 8])
            .style(style::quiet)
            .on_press_maybe(app.loaded.then_some(to))
    };
    list = list.push(extra("plus", "Add a calendar", Message::AskCalendar(None)));
    let small = month_grid(app, app.small, Some(app.day), &Message::TurnSmall, &Message::Go);
    container(
        column![
            new,
            small,
            scrollable(list).direction(style::slim()).height(Length::Fill),
            container(space()).height(1).width(Length::Fill).style(style::line),
            extra("transfer", "Import or export", Message::AskTransfer),
        ]
        .spacing(14),
    )
    .width(side())
    .height(Length::Fill)
    .padding([18, 14])
    .into()
}

/// The small month: in the sidebar, and where a date is chosen.
fn month_grid<'a>(app: &Reckoning, month: NaiveDate, chosen: Option<NaiveDate>, turn: &dyn Fn(i32) -> Message, pick: &dyn Fn(NaiveDate) -> Message) -> Piece<'a> {
    let p = style::colours();
    let arrow = |name: &str, by: i32| button(style::icon(name, 17.0, style::c(p.text))).padding(6).style(style::plain).on_press(turn(by));
    let head = row![
        arrow("left", -1),
        container(text(month.format("%B %Y").to_string()).size(px(15.0))).center_x(Length::Fill),
        arrow("right", 1),
    ]
    .align_y(Alignment::Center);
    let from = dates::week(month, app.start);
    let mut names = row![];
    for n in 0..7 {
        let name: String = dates::days(from, n).format("%a").to_string().chars().take(2).collect();
        names = names.push(container(text(name).size(px(12.0)).style(style::muted)).center_x(Length::Fill));
    }
    let mut grid = column![head, names].spacing(3);
    for week in 0..6 {
        let mut line = row![].spacing(1);
        for n in 0..7 {
            let day = dates::days(from, week * 7 + n);
            let mark: Piece<'a> = if app.dots.contains(&day) { container(space()).width(4).height(4).style(style::dot(style::c(p.accent))).into() } else { space().height(4).into() };
            let face = column![text(day.day().to_string()).size(px(13.0)).line_height(1.15), mark].align_x(Alignment::Center).width(Length::Fill);
            line = line.push(
                button(face)
                    .width(Length::Fill)
                    .padding([3, 0])
                    .style(style::small_day(dates::first(day) == dates::first(month), day == app.now.date(), Some(day) == chosen))
                    .on_press(pick(day)),
            );
        }
        grid = grid.push(line);
    }
    grid.into()
}

// ---- The page

fn page(app: &Reckoning) -> Piece<'_> {
    let mut all = column![tools(app)];
    // Always something here, so that the page below keeps its place, and how
    // far it's scrolled, when a banner comes or goes.
    all = all.push(if let Some(why) = &app.error {
        banner(why, "Try again", Message::Retry)
    } else if !app.problems.is_empty() {
        let words = if app.problems.len() == 1 { "1 thing couldn't be shown in full." } else { "Some things couldn't be shown in full." };
        banner(words, "Details", Message::Problems)
    } else {
        container(space()).height(0).into()
    });
    all = all.push(container(space()).height(1).width(Length::Fill).style(style::line));
    let main = match (&app.found, app.view) {
        (Some(found), _) => results(app, found),
        (None, View::Month) => responsive(move |size| month(app, size)).into(),
        (None, _) => hours(app),
    };
    all.push(main).width(Length::Fill).height(Length::Fill).into()
}

fn banner<'a>(words: &'a str, action: &'a str, message: Message) -> Piece<'a> {
    container(row![text(words).size(px(14.0)).width(Length::Fill), press(action, style::outline, Some(message))].spacing(14).align_y(Alignment::Center))
        .padding([6, 24])
        .width(Length::Fill)
        .style(style::banner)
        .into()
}

fn heading(app: &Reckoning) -> String {
    match app.view {
        View::Month => app.day.format("%B %Y").to_string(),
        View::Day => app.day.format("%A, %B %-d").to_string(),
        View::Week => {
            let a = dates::week(app.day, app.start);
            let b = dates::days(a, 6);
            if a.month() == b.month() { format!("{} – {}", a.format("%B %-d"), b.day()) } else { format!("{} – {}", a.format("%b %-d"), b.format("%b %-d")) }
        }
    }
}

fn tools(app: &Reckoning) -> Piece<'_> {
    let p = style::colours();
    let arrow = |name: &str, by: i32| button(style::icon(name, 20.0, style::c(p.text))).padding(8).style(style::plain).on_press(Message::Step(by));
    let find = container(
        row![
            style::icon("search", 18.0, style::c(p.muted)),
            text_input("Search events", &app.query).id(SEARCH).on_input(Message::Query).style(style::search_input).size(px(15.0)).padding([8, 2]),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([0, 12])
    .width(px(205.0))
    .style(style::search_box);
    let segment = |words: &'static str, view: View| {
        button(text(words).size(px(15.0))).padding([8, 15]).style(style::segment(app.view == view && app.found.is_none())).on_press(Message::Show(view))
    };
    let views = container(row![segment("Month", View::Month), segment("Week", View::Week), segment("Day", View::Day)]).style(style::frame);
    let title = container(text(heading(app)).size(px(26.0)).font(style::strong(fonts::TITLE)).wrapping(NONE)).width(Length::Fill).clip(true);
    container(
        row![press("Today", style::outline, Some(Message::Today)), arrow("left", -1), arrow("right", 1), title, find, views].spacing(9).align_y(Alignment::Center),
    )
    .height(top() - 1.0)
    .center_y(top() - 1.0)
    .padding([0, 24])
    .into()
}

fn shown(app: &Reckoning) -> impl Iterator<Item = &Event> {
    app.events.iter().filter(|e| !app.hidden.contains(&e.calendar))
}

fn ink(app: &Reckoning, event: &Event) -> Color {
    style::ink(app.calendar(&event.calendar).and_then(|k| k.colour.as_deref()))
}

/// What's written on an event.
fn named(event: &Event) -> &str {
    if event.title.trim().is_empty() { "(No title)" } else { &event.title }
}

/// An event as a bar or a line, `at` its top left corner in the window.
fn chip<'a>(app: &'a Reckoning, event: &'a Event, at: Point) -> Piece<'a> {
    let size = px(13.0);
    let name = text(named(event)).size(size).wrapping(NONE);
    let press = Message::Open(event.clone(), at);
    if dates::is_long(event) {
        button(name).padding([1, 7]).width(Length::Fill).height(Length::Fill).clip(true).style(style::event(ink(app, event))).radius(6.0).on_press(press).into()
    } else {
        let face = row![
            container(space()).width(8).height(8).style(style::dot(ink(app, event))),
            text(dates::brief(event.start.time(), app.full)).size(size).style(style::muted).wrapping(NONE),
            name,
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        button(face).padding([1, 6]).width(Length::Fill).height(Length::Fill).clip(true).style(style::plain).radius(6.0).on_press(press).into()
    }
}

fn month(app: &Reckoning, size: Size) -> Piece<'_> {
    let (from, weeks) = dates::page(app.day, app.start);
    let names = px(30.0);
    let (column, row) = (size.width / 7.0, (size.height - names) / weeks as f32);
    let (number, bar) = (px(32.0), px(24.0));
    let fits = (((row - number - 2.0) / bar).floor().max(0.0)) as usize;
    // Where the page is in the window: banners push it down.
    let under = top() + 1.0 + if app.error.is_some() || !app.problems.is_empty() { px(46.0) } else { 0.0 };

    let mut board = Board::new(Length::Fill, Length::Fill).on_press(move |at: Point| {
        let week = (((at.y - names).max(0.0) / row) as i64).min(weeks as i64 - 1);
        let day = dates::days(from, week * 7 + ((at.x / column) as i64).min(6));
        if at.y < names { Message::Nothing } else { Message::New(day.and_hms_opt(9, 0, 0).expect("nine o'clock")) }
    });
    for n in 0..7 {
        let name = text(dates::days(from, n).format("%A").to_string()).size(px(13.0)).style(style::muted).wrapping(NONE);
        board.put(n as f32 * column, 0.0, column, names, container(name).center_y(Length::Fill).padding([0, 10]).clip(true));
    }
    for week in 0..weeks {
        let y = names + week as f32 * row;
        let monday = dates::days(from, week as i64 * 7);
        for n in 0..7 {
            let day = dates::days(monday, n as i64);
            let x = n as f32 * column;
            let here = dates::first(day) == dates::first(app.day);
            if !here {
                board.put(x, y, column, row, container(space()).width(Length::Fill).height(Length::Fill).style(style::other_month));
            }
            if n > 0 {
                board.put(x, y, 1.0, row, container(space()).width(1).height(Length::Fill).style(style::line));
            }
            let mut figure = text(day.day().to_string()).size(px(14.0));
            if !here {
                figure = figure.style(style::muted);
            }
            let mut figure = container(figure).center_x(px(28.0)).padding([1, 0]);
            if day == app.now.date() {
                figure = figure.style(style::today);
            }
            board.put(x + 6.0, y + 5.0, px(30.0), number, figure);
        }
        board.put(0.0, y, size.width, 1.0, container(space()).width(Length::Fill).height(1).style(style::line));

        // Longest first among those that start together, so bars line up.
        let mut events: Vec<(&Event, usize, usize)> = shown(app)
            .filter_map(|e| {
                let (first, last) = dates::spans(e);
                // One that runs past midnight is on the day it starts.
                let last = if dates::is_long(e) { last } else { first };
                let a = (first - monday).num_days().max(0);
                let b = (last - monday).num_days().min(6);
                (a <= b).then_some((e, a as usize, b as usize))
            })
            .collect();
        events.sort_by_key(|(e, a, b)| (!dates::is_long(e), *a, std::cmp::Reverse(*b), e.start));
        let places = dates::rows(&events.iter().map(|(_, a, b)| (*a, *b)).collect::<Vec<_>>(), 7);
        let mut many = [0usize; 7];
        for (&(_, a, b), _) in events.iter().zip(&places) {
            many[a..=b].iter_mut().for_each(|n| *n += 1);
        }
        let mut tallest = [0usize; 7];
        for (&(_, a, b), &place) in events.iter().zip(&places) {
            tallest[a..=b].iter_mut().for_each(|t| *t = (*t).max(place + 1));
        }
        let mut seen = [0usize; 7];
        for (&(event, a, b), &place) in events.iter().zip(&places) {
            // A day with more than fits keeps its last line for saying so.
            let room = (a..=b).all(|n| place < if tallest[n] > fits { fits.saturating_sub(1) } else { fits });
            if room {
                seen[a..=b].iter_mut().for_each(|n| *n += 1);
                let (x, w) = (a as f32 * column + 4.0, (b - a + 1) as f32 * column - 8.0);
                let top = y + number + place as f32 * bar;
                board.put(x, top, w, bar - 2.0, chip(app, event, Point::new(side() + 1.0 + x, under + top)));
            }
        }
        for n in 0..7 {
            let more = many[n] - seen[n];
            if more > 0 && fits > 0 {
                let day = dates::days(monday, n as i64);
                let words = button(text(format!("{more} more")).size(px(12.0)).wrapping(NONE)).padding([1, 6]).height(Length::Fill).style(style::quiet).radius(6.0).on_press(Message::Visit(day));
                board.put(n as f32 * column + 4.0, y + number + (fits - 1) as f32 * bar, column - 8.0, bar - 2.0, words);
            }
        }
    }
    board.into()
}

fn hours(app: &Reckoning) -> Piece<'_> {
    responsive(move |size| hour_page(app, size)).into()
}

fn hour_page(app: &Reckoning, size: Size) -> Piece<'_> {
    let (from, to) = app.span();
    let count = (to - from).num_days() as usize;
    let gutter = px(64.0);
    let column = (size.width - gutter - 12.0) / count as f32;
    let x = move |n: usize| gutter + n as f32 * column;
    let day = move |n: usize| dates::days(from, n as i64);
    let under = top() + 1.0 + if app.error.is_some() || !app.problems.is_empty() { px(46.0) } else { 0.0 };
    let mut all = column![];
    let mut used = under;

    if count > 1 {
        let height = px(46.0);
        let mut board = Board::new(Length::Fill, height);
        for n in 0..count {
            let date = day(n);
            let mut figure = container(text(date.day().to_string()).size(px(19.0))).padding([1, 6]);
            if date == app.now.date() {
                figure = figure.style(style::today);
            }
            let face = row![text(date.format("%a").to_string()).size(px(13.0)).style(style::muted), figure].spacing(4).align_y(Alignment::Center);
            board.put(x(n), 0.0, column, height, button(face).padding([6, 9]).height(Length::Fill).style(style::plain).on_press(Message::Visit(date)));
        }
        all = all.push(board).push(container(space()).height(1).width(Length::Fill).style(style::line));
        used += height + 1.0;
    }

    let long: Vec<(&Event, usize, usize)> = shown(app)
        .filter(|e| dates::is_long(e))
        .filter_map(|e| {
            let (first, last) = dates::spans(e);
            let (a, b) = ((first - from).num_days().max(0), (last - from).num_days().min(count as i64 - 1));
            (a <= b).then_some((e, a as usize, b as usize))
        })
        .collect();
    let places = dates::rows(&long.iter().map(|(_, a, b)| (*a, *b)).collect::<Vec<_>>(), count);
    let bar = px(25.0);
    // Past a few, they scroll.
    let height = (places.iter().max().map_or(0, |m| m + 1) as f32 * bar + 6.0).max(px(31.0));
    let mut board = Board::new(Length::Fill, height);
    board.put(10.0, 6.0, gutter, bar, text("All day").size(px(12.0)).style(style::muted));
    for (&(event, a, b), place) in long.iter().zip(places) {
        let y = 4.0 + place as f32 * bar;
        board.put(x(a) + 3.0, y, (b - a + 1) as f32 * column - 6.0, bar - 2.0, chip(app, event, Point::new(side() + 1.0 + x(a), used + y)));
    }
    let shown_height = height.min(px(112.0));
    all = all.push(scrollable(board).direction(style::slim()).height(shown_height)).push(container(space()).height(1).width(Length::Fill).style(style::line));
    used += shown_height + 1.0;

    let tall = hour() * 24.0;
    let mut board = Board::new(Length::Fill, tall).on_press(move |at: Point| {
        if at.x < gutter {
            return Message::Nothing;
        }
        let n = (((at.x - gutter) / column) as usize).min(count - 1);
        Message::New(day(n).and_time(editor::half_hour(at.y / hour() * 60.0)))
    });
    for n in 0..count {
        if day(n) == app.now.date() && count > 1 {
            board.put(x(n), 0.0, column, tall, container(space()).width(Length::Fill).height(Length::Fill).style(style::today_column));
        }
        board.put(x(n), 0.0, 1.0, tall, container(space()).width(1).height(Length::Fill).style(style::faint_line));
    }
    for h in 1..24u32 {
        let y = h as f32 * hour();
        let at = NaiveTime::from_hms_opt(h, 0, 0).expect("an hour");
        board.put(gutter, y, size.width - gutter - 12.0, 1.0, container(space()).width(Length::Fill).height(1).style(style::faint_line));
        board.put(10.0, y - px(9.0), gutter - 12.0, px(20.0), text(clock::time(at, app.full)).size(px(12.0)).style(style::muted).wrapping(NONE));
    }
    for n in 0..count {
        let mut events: Vec<(&Event, f32, f32)> = shown(app).filter(|e| !dates::is_long(e)).filter_map(|e| dates::minutes(e, day(n)).map(|(a, b)| (e, a, b))).collect();
        events.sort_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)));
        // Never so short that its name can't be read.
        let least = 24.0 / hour() * px(1.0) * 60.0;
        let stretches: Vec<(f32, f32)> = events.iter().map(|(_, a, b)| (*a, b.max(a + least))).collect();
        for ((event, start, _), ((_, end), (lane, lanes))) in events.iter().zip(stretches.iter().zip(dates::lanes(&stretches))) {
            let width = (column - 8.0) / lanes as f32;
            let (left, y) = (x(n) + 3.0 + lane as f32 * width, start / 60.0 * hour() + 1.0);
            let height = (end - start) / 60.0 * hour() - 2.0;
            let name = text(named(event)).size(px(13.0)).font(style::strong(fonts::interface())).wrapping(NONE).line_height(1.3);
            let face: Piece<'_> = if height >= px(40.0) {
                let mut under = clock::time(event.start.time(), app.full);
                if count == 1 && !event.place.is_empty() {
                    under = format!("{under} · {}", event.place);
                }
                column![name, text(under).size(px(13.0)).style(style::muted).wrapping(NONE).line_height(1.3)].into()
            } else {
                name.into()
            };
            // Its place in the window when it's pressed, scrolled as it is.
            let at = Point::new(side() + 1.0 + left, used + y - app.scrolled);
            board.put(
                left,
                y,
                width - 3.0,
                height,
                button(face).padding([2, 8]).width(Length::Fill).height(Length::Fill).clip(true).style(style::event(ink(app, event))).radius(7.0).on_press(Message::Open((*event).clone(), at)),
            );
        }
        if day(n) == app.now.date() {
            let y = app.now.num_seconds_from_midnight() as f32 / 3600.0 * hour();
            board.put(x(n), y - 1.0, column, 2.0, container(space()).width(Length::Fill).height(2).style(style::now));
            board.put(x(n) - 4.0, y - 5.0, 10.0, 10.0, container(space()).width(10).height(10).style(style::now));
        }
    }
    all.push(scrollable(board).id(HOURS).direction(style::slim()).height(Length::Fill).on_scroll(|v| Message::Scrolled(v.absolute_offset().y))).into()
}

fn results<'a>(app: &'a Reckoning, found: &'a [Event]) -> Piece<'a> {
    if found.is_empty() {
        return center(text(format!("No events match “{}”.", app.query.trim())).size(px(16.0)).style(style::muted)).into();
    }
    let mut list = column![];
    for (n, event) in found.iter().take(200).enumerate() {
        let mut when = event.start.format("%a, %b %-d, %Y").to_string();
        if !event.all_day {
            when = format!("{when}, {}", clock::time(event.start.time(), app.full));
        }
        let face = row![
            container(space()).width(11).height(11).style(style::dot(ink(app, event))),
            container(text(named(event)).size(px(16.0)).wrapping(NONE)).width(Length::Fill).clip(true),
            text(when).size(px(15.0)).style(style::muted),
        ]
        .spacing(14)
        .align_y(Alignment::Center);
        let at = Point::new(side() + px(260.0), top() + (n.min(8) as f32) * px(48.0));
        list = list.push(button(face).width(Length::Fill).padding([12, 24]).style(style::plain).on_press(Message::Open(event.clone(), at)));
        list = list.push(container(space()).height(1).width(Length::Fill).style(style::faint_line));
    }
    scrollable(list).direction(style::slim()).height(Length::Fill).into()
}

// ---- Cards and dialogs

/// An event's details, beside it.
fn info<'a>(app: &'a Reckoning, event: &'a Event, at: Point) -> Piece<'a> {
    let p = style::colours();
    let Dialog::Info { details, .. } = &app.dialog else { return space().into() };
    let line = |name: &str, words: String| row![style::icon(name, 18.0, style::c(p.muted)), text(words).size(px(14.0)).width(Length::Fill)].spacing(10);
    let title = row![
        text(named(event)).size(px(18.0)).font(style::strong(fonts::interface())).width(Length::Fill),
        button(style::icon("close", 18.0, style::c(p.text))).padding(6).style(style::plain).on_press(Message::Dismiss),
    ]
    .spacing(8);
    let mut body = column![title, line("clock", dates::when(event, app.full))].spacing(7);
    if !event.place.is_empty() {
        body = body.push(line("place", event.place.clone()));
    }
    let ready = match details {
        Some(Ok(d)) => {
            if d.repeat.is_some() {
                body = body.push(line("repeat", editor::repeat_words(d.repeat.as_deref())));
            }
            body = body.push(line("bell", editor::reminder_words(&d.reminders, d.all_day)));
            Some(d)
        }
        Some(Err(why)) => {
            body = body.push(text(why).size(px(14.0)).style(style::warn));
            None
        }
        None => None,
    };
    let calendar = app.calendar(&event.calendar).map_or("", |k| &k.name);
    body = body.push(
        row![container(container(space()).width(12).height(12).style(style::dot(ink(app, event)))).center_x(18), text(calendar).size(px(14.0)).style(style::muted)]
            .spacing(10)
            .align_y(Alignment::Center),
    );
    if let Some(d) = ready.filter(|d| !d.notes.is_empty()) {
        body = body.push(scrollable(text(&d.notes).size(px(14.0))).direction(style::slim()).height(Length::Shrink));
    }
    let buttons = row![
        press("Delete", style::danger, ready.map(|_| Message::AskDelete(event.clone()))),
        space().width(Length::Fill),
        press("Edit", style::filled, ready.map(|_| Message::EditThis)),
    ];
    let wide = px(330.0);
    let card = container(body.push(space().height(4)).push(buttons)).id(DIALOG).padding([16, 18]).width(wide).max_height(px(440.0)).style(style::card);
    let card = responsive_card(card.into(), at, wide);
    opaque(mouse_area(card).on_press(Message::Dismiss))
}

/// A card near a place in the window, all of it inside.
fn responsive_card<'a>(card: Piece<'a>, at: Point, wide: f32) -> Piece<'a> {
    // `responsive` builds its contents each time, and a card can be built
    // only once: pin it, and let the places above say where there's room.
    let x = if at.x > side() + wide + 40.0 { at.x - wide - 10.0 } else { at.x + px(170.0) };
    let y = (at.y - 20.0).clamp(10.0, px(330.0));
    pin(opaque(card)).x(x).y(y).into()
}

fn dialog(app: &Reckoning) -> Piece<'_> {
    let (card, outside): (Piece<'_>, Message) = match &app.dialog {
        // A click outside doesn't throw away what was typed.
        Dialog::Editor(editor) => {
            let front = editor.view(&app.calendars);
            let Some((_, shown)) = editor.picking else { return veil(front, Message::Nothing) };
            let grid = month_grid(app, shown, None, &|by| Message::Edit(Edit::Turn(by)), &|day| Message::Edit(Edit::Day(day)));
            let grid = container(grid).padding(14).width(px(290.0)).style(style::card);
            return stack![veil_plain(front), veil(grid.into(), Message::Edit(Edit::Pick(None)))].into();
        }
        Dialog::Scope(doing) => (scope(doing), Message::Dismiss),
        Dialog::Delete(event) => {
            let words = column![text(dates::when(event, app.full)).size(px(15.0)).style(style::muted)];
            let keys = vec![press("Cancel", style::outline, Some(Message::Dismiss)), press("Delete", style::danger, Some(Message::Scoped(Scope::All)))];
            (plain_card(format!("Delete “{}”?", named(event)), words.into(), keys), Message::Dismiss)
        }
        Dialog::Calendar { id, name, colour, error } => (calendar_card(id.is_some(), name, colour, error.as_deref()), Message::Nothing),
        Dialog::Transfer { calendar, file, error } => (transfer(app, calendar, file.as_ref().map(|f| &f.0), error.as_deref()), Message::Dismiss),
        Dialog::Words { title, lines } => {
            let mut list = column![].spacing(8);
            for line in lines {
                list = list.push(text(line).size(px(15.0)));
            }
            let list = container(scrollable(list).direction(style::slim())).max_height(px(320.0));
            (plain_card(title.clone(), list.into(), vec![press("OK", style::filled, Some(Message::Dismiss))]), Message::Dismiss)
        }
        Dialog::None | Dialog::Info { .. } => return space().into(),
    };
    veil(card, outside)
}

fn veil<'a>(card: Piece<'a>, outside: Message) -> Piece<'a> {
    let card = container(opaque(card)).id(DIALOG);
    opaque(mouse_area(center(card).style(style::veil)).on_press(outside))
}

/// Behind another veil, and out of the keyboard's reach.
fn veil_plain(card: Piece<'_>) -> Piece<'_> {
    opaque(center(card).style(style::veil))
}

fn plain_card<'a>(title: String, body: Piece<'a>, keys: Vec<Piece<'a>>) -> Piece<'a> {
    let keys = row![space().width(Length::Fill)].extend(keys).spacing(10);
    container(column![text(title).size(px(21.0)).font(style::strong(fonts::TITLE)), body, space().height(2), keys].spacing(14)).padding([22, 24]).width(px(480.0)).style(style::card).into()
}

fn scope(doing: &Doing) -> Piece<'_> {
    let verb = if matches!(doing, Doing::Save(..)) { "Change" } else { "Delete" };
    let option = |words: &'static str, more: &'static str, scope: Scope| {
        button(column![text(words).size(px(16.0)), text(more).size(px(13.0)).style(style::muted)]).width(Length::Fill).padding([10, 14]).style(style::choice).on_press(Message::Scoped(scope))
    };
    let list = column![
        option("This event", "The others stay as they are.", Scope::This),
        option("This and later events", "Earlier ones stay as they are.", Scope::Later),
        option("All events", "Every one, past and future.", Scope::All),
    ]
    .spacing(8);
    plain_card(format!("{verb} a repeating event"), list.into(), vec![press("Cancel", style::outline, Some(Message::Dismiss))])
}

fn calendar_card<'a>(known: bool, name: &'a str, colour: &'a str, error: Option<&'a str>) -> Piece<'a> {
    let field = text_input("Its name", name).id(editor::TITLE).on_input(Message::CalendarName).on_submit(Message::KeepCalendar).size(px(15.0)).padding([9, 12]).style(style::input);
    let mut swatches = row![].spacing(10);
    for (kept, _, _) in style::PALETTE {
        let chosen = kept.eq_ignore_ascii_case(colour);
        swatches = swatches.push(button(space()).width(30).height(30).style(style::swatch(style::ink(Some(kept)), chosen)).radius(17.0).on_press(Message::CalendarColour(kept.into())));
    }
    let mut body = column![field].spacing(14);
    if let Some(why) = error {
        body = body.push(text(why).size(px(14.0)).style(style::warn));
    }
    let keys = vec![press("Cancel", style::outline, Some(Message::Dismiss)), press(if known { "Save" } else { "Add" }, style::filled, Some(Message::KeepCalendar))];
    plain_card(if known { "Edit calendar".into() } else { "Add a calendar".into() }, body.push(swatches).into(), keys)
}

fn transfer<'a>(app: &'a Reckoning, calendar: &'a str, file: Option<&'a std::path::PathBuf>, error: Option<&'a str>) -> Piece<'a> {
    let choices: Vec<editor::Choice<String>> = app.calendars.iter().map(|k| editor::Choice(k.id.clone(), k.name.clone())).collect();
    let chosen = if calendar.is_empty() { app.calendars.first().map(|k| k.id.clone()).unwrap_or_default() } else { calendar.to_string() };
    let which = picker(choices, &chosen, Message::TransferTo, Length::Fill);
    let mut body = column![].spacing(14);
    let (title, keys) = match file {
        Some(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            body = body.push(text(format!("Add the events in “{name}” to:")).size(px(15.0)));
            ("Import a file", vec![press("Cancel", style::outline, Some(Message::Dismiss)), press("Import", style::filled, (!app.calendars.is_empty()).then_some(Message::Import))])
        }
        None => {
            body = body.push(text("Bring events in from a calendar file, or save a calendar as one.").size(px(15.0)).style(style::muted));
            (
                "Import or export",
                vec![press("Cancel", style::outline, Some(Message::Dismiss)), press("Export…", style::outline, Some(Message::Export)), press("Import a file…", style::filled, Some(Message::PickFile))],
            )
        }
    };
    body = body.push(which);
    if let Some(why) = error {
        body = body.push(text(why).size(px(14.0)).style(style::warn));
    }
    plain_card(title.into(), body.into(), keys)
}
