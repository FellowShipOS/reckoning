//! The session's theme, worn as Fellowship's other apps wear it.

use fellowship_theme::{Colours, Mode, Rgb};
use iced::overlay::menu;
use iced::widget::{button, container, pick_list, scrollable, svg, text, text_editor, text_input, toggler};
use iced::{Background, Border, Color, Element, Font, Shadow, Theme, theme::Palette};

/// Colours for calendars: as kept in their files, as shown on a light
/// theme, and in words.
pub const PALETTE: [(&str, &str, &str); 8] = [
    ("#C5A465", "#8A6A2C", "Gold"),
    ("#86B88A", "#3F7A46", "Green"),
    ("#7FA9C4", "#33658A", "Blue"),
    ("#D08C8C", "#A0485A", "Rose"),
    ("#A99BC8", "#66548F", "Violet"),
    ("#D99A5B", "#9A5A16", "Orange"),
    ("#6FB5AC", "#2C736B", "Teal"),
    ("#A8ADA4", "#5E645C", "Grey"),
];

pub fn colours() -> Colours {
    fellowship_theme::colours()
}

pub fn c(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.0, rgb.1, rgb.2)
}

/// A calendar's colour.
pub fn ink(kept: Option<&str>) -> Color {
    let kept = kept.unwrap_or(PALETTE[0].0);
    let light = fellowship_theme::mode() == Mode::Light;
    let shown = PALETTE.iter().find(|p| light && p.0.eq_ignore_ascii_case(kept)).map_or(kept, |p| p.1);
    Rgb::parse(shown.get(..7).unwrap_or(shown)).map_or(c(colours().accent), c)
}

pub fn theme() -> Theme {
    let p = colours();
    Theme::custom(
        fellowship_theme::current().0.name.clone(),
        Palette { background: c(p.bg), text: c(p.text), primary: c(p.accent), success: c(p.good), warning: c(p.warning), danger: c(p.bad) },
    )
}

pub fn strong(name: &'static str) -> Font {
    Font { weight: iced::font::Weight::Semibold, ..Font::with_name(name) }
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t)
}

fn edge(color: Color, radius: f32) -> Border {
    Border { color, width: 1.0, radius: radius.into() }
}

fn fill(color: Color) -> Option<Background> {
    Some(Background::Color(color))
}

fn hovered(status: button::Status) -> bool {
    matches!(status, button::Status::Hovered | button::Status::Pressed)
}

pub fn page(_: &Theme) -> container::Style {
    container::Style { background: fill(c(colours().bg)), text_color: Some(c(colours().text)), ..Default::default() }
}

pub fn line(_: &Theme) -> container::Style {
    container::Style { background: fill(c(colours().border)), ..Default::default() }
}

pub fn faint_line(_: &Theme) -> container::Style {
    let p = colours();
    container::Style { background: fill(mix(c(p.bg), c(p.border), 0.6)), ..Default::default() }
}

pub fn other_month(_: &Theme) -> container::Style {
    container::Style { background: fill(c(colours().surface_sunk)), ..Default::default() }
}

pub fn today_column(_: &Theme) -> container::Style {
    let p = colours();
    container::Style { background: fill(mix(c(p.bg), c(p.accent), 0.07)), ..Default::default() }
}

/// Today's number: an accent wash with an accent edge, as under the clock.
pub fn today(_: &Theme) -> container::Style {
    let p = colours();
    container::Style {
        background: fill(Color { a: 0.28, ..c(p.accent) }),
        text_color: Some(c(p.text)),
        border: edge(Color { a: 0.8, ..c(p.accent) }, 7.0),
        ..Default::default()
    }
}

pub fn now(_: &Theme) -> container::Style {
    container::Style { background: fill(c(colours().bad)), border: Border { radius: 5.0.into(), ..Default::default() }, ..Default::default() }
}

pub fn card(_: &Theme) -> container::Style {
    let p = colours();
    container::Style {
        background: fill(c(p.surface)),
        text_color: Some(c(p.text)),
        border: edge(c(p.border), 12.0),
        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.45), offset: [0.0, 6.0].into(), blur_radius: 18.0 },
        ..Default::default()
    }
}

pub fn veil(_: &Theme) -> container::Style {
    container::Style { background: fill(Color::from_rgba(0.0, 0.0, 0.0, 0.45)), ..Default::default() }
}

pub fn banner(_: &Theme) -> container::Style {
    let p = colours();
    container::Style { background: fill(mix(c(p.surface), c(p.warning), 0.14)), text_color: Some(c(p.text)), ..Default::default() }
}

pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: fill(color), border: Border { radius: 6.0.into(), ..Default::default() }, ..Default::default() }
}

/// A calendar's box in the sidebar, filled when its events are shown.
pub fn tick_box(color: Color, on: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: on.then_some(Background::Color(color)), border: Border { color, width: 2.0, radius: 5.0.into() }, ..Default::default() }
}

pub fn frame(_: &Theme) -> container::Style {
    container::Style { border: edge(c(colours().border), 8.0), ..Default::default() }
}

pub fn search_box(_: &Theme) -> container::Style {
    let p = colours();
    container::Style { background: fill(c(p.bg)), border: edge(c(p.border), 8.0), ..Default::default() }
}

pub fn muted(_: &Theme) -> text::Style {
    text::Style { color: Some(c(colours().muted)) }
}

pub fn warn(_: &Theme) -> text::Style {
    text::Style { color: Some(c(colours().bad)) }
}

fn base(text_color: Color) -> button::Style {
    button::Style { background: None, text_color, border: Border { radius: 8.0.into(), ..Default::default() }, shadow: Shadow::default(), snap: true }
}

pub fn plain(_: &Theme, status: button::Status) -> button::Style {
    let p = colours();
    button::Style { background: hovered(status).then(|| Background::Color(c(p.raised))), ..base(c(p.text)) }
}

pub fn quiet(theme: &Theme, status: button::Status) -> button::Style {
    button::Style { text_color: c(colours().muted), ..plain(theme, status) }
}

pub fn filled(_: &Theme, status: button::Status) -> button::Style {
    let p = colours();
    let accent = c(p.accent);
    let shade = match status {
        button::Status::Hovered | button::Status::Pressed => mix(accent, c(p.text), 0.2),
        button::Status::Disabled => mix(c(p.surface), accent, 0.35),
        button::Status::Active => accent,
    };
    button::Style { background: fill(shade), border: Border { radius: 7.0.into(), ..Default::default() }, ..base(c(p.accent_text)) }
}

pub fn outline(_: &Theme, status: button::Status) -> button::Style {
    lined(c(colours().accent), status)
}

pub fn danger(_: &Theme, status: button::Status) -> button::Style {
    lined(c(colours().bad), status)
}

fn lined(color: Color, status: button::Status) -> button::Style {
    let color = if status == button::Status::Disabled { c(colours().border) } else { color };
    button::Style { background: hovered(status).then_some(Background::Color(Color { a: 0.18, ..color })), border: edge(color, 7.0), ..base(color) }
}

/// One of Month, Week and Day.
pub fn segment(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let p = colours();
        let background = if chosen { fill(mix(c(p.bg), c(p.accent), 0.28)) } else { hovered(status).then(|| Background::Color(c(p.raised))) };
        button::Style { background, border: Border { radius: 7.0.into(), ..Default::default() }, ..base(c(p.text)) }
    }
}

pub fn choice(_: &Theme, status: button::Status) -> button::Style {
    let p = colours();
    button::Style { background: fill(c(p.raised)), border: edge(if hovered(status) { c(p.accent) } else { c(p.border) }, 8.0), ..base(c(p.text)) }
}

/// A day in the small month.
pub fn small_day(here: bool, today: bool, chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let p = colours();
        let mut style = base(if here { c(p.text) } else { mix(c(p.bg), c(p.muted), 0.65) });
        if hovered(status) {
            style.background = fill(c(p.raised));
        }
        if today {
            style.background = fill(Color { a: 0.28, ..c(p.accent) });
            style.border = edge(Color { a: 0.8, ..c(p.accent) }, 7.0);
        } else if chosen {
            style.border = edge(c(p.muted), 7.0);
        }
        style
    }
}

pub fn swatch(color: Color, chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, _| {
        let p = colours();
        button::Style { background: fill(color), border: Border { color: if chosen { c(p.text) } else { Color::TRANSPARENT }, width: 3.0, radius: 15.0.into() }, ..base(c(p.text)) }
    }
}

/// An event with a body: all-day ones, and those among the hours.
pub fn event(color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let p = colours();
        let tint = if fellowship_theme::mode() == Mode::Light { 0.20 } else { 0.28 };
        button::Style {
            background: fill(mix(c(p.surface), color, if hovered(status) { tint + 0.12 } else { tint })),
            border: edge(mix(c(p.surface), color, 0.7), 6.0),
            ..base(c(p.text))
        }
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let p = colours();
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(c(p.bg)),
        border: edge(c(if focused { p.accent } else { p.border }), 8.0),
        icon: c(p.muted),
        placeholder: c(p.muted),
        value: c(p.text),
        selection: Color { a: 0.4, ..c(p.accent) },
    }
}

pub fn search_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style { background: Background::Color(Color::TRANSPARENT), border: Border::default(), ..input(theme, status) }
}

pub fn notes(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let p = colours();
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: Background::Color(c(p.bg)),
        border: edge(c(if focused { p.accent } else { p.border }), 8.0),
        placeholder: c(p.muted),
        value: c(p.text),
        selection: Color { a: 0.4, ..c(p.accent) },
    }
}

/// A date in the editor: pressed, the month opens.
pub fn field(_: &Theme, status: button::Status) -> button::Style {
    let p = colours();
    button::Style { background: fill(c(p.bg)), border: edge(c(if hovered(status) { p.accent } else { p.border }), 8.0), ..base(c(p.text)) }
}

pub fn pick(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    let p = colours();
    let on = !matches!(status, pick_list::Status::Active);
    pick_list::Style {
        text_color: c(p.text),
        placeholder_color: c(p.muted),
        handle_color: c(p.muted),
        background: Background::Color(c(p.bg)),
        border: edge(c(if on { p.accent } else { p.border }), 8.0),
    }
}

pub fn menu(_: &Theme) -> menu::Style {
    let p = colours();
    menu::Style {
        background: Background::Color(c(p.surface)),
        border: edge(c(p.border), 8.0),
        text_color: c(p.text),
        selected_text_color: c(p.text),
        selected_background: Background::Color(mix(c(p.raised), c(p.accent), 0.28)),
        shadow: Shadow::default(),
    }
}

pub fn switch(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let p = colours();
    let on = matches!(status, toggler::Status::Active { is_toggled: true } | toggler::Status::Hovered { is_toggled: true });
    toggler::Style {
        background: Background::Color(c(if on { p.accent } else { p.raised })),
        background_border_width: 1.0,
        background_border_color: c(p.border),
        foreground: Background::Color(c(if on { p.accent_text } else { p.muted })),
        ..toggler::default(theme, status)
    }
}

/// A slim scrollbar.
pub fn slim() -> scrollable::Direction {
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(8).scroller_width(6).margin(2))
}

/// A line drawing in a colour.
pub fn icon<'a, M: 'a>(name: &str, size: f32, color: Color) -> Element<'a, M> {
    let path = match name {
        "left" => "M15 5l-7 7 7 7",
        "right" => "M9 5l7 7-7 7",
        "search" => "M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM20 20l-4.8-4.8",
        "check" => "M4 12l6 6L20 6",
        "close" => "M5 5l14 14M19 5L5 19",
        "clock" => "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v5.5l3.5 2",
        "place" => "M12 21s7-6.5 7-11.5a7 7 0 1 0-14 0C5 14.5 12 21 12 21zM12 12a2.3 2.3 0 1 0 0-4.6 2.3 2.3 0 0 0 0 4.6z",
        "bell" => "M6 17v-6a6 6 0 1 1 12 0v6l1.5 2h-15zM10 21.5h4",
        "repeat" => "M4 11a7.5 7.5 0 0 1 13-4.5L20 9M20 4v5h-5M20 13a7.5 7.5 0 0 1-13 4.5L4 15M4 20v-5h5",
        "plus" => "M12 5v14M5 12h14",
        "edit" => "M5 19l1-4L16 5l3 3L9 18z",
        _ => "M8 20V5M8 5L4.5 8.500M8 5l3.500 3.500M16 4v15M16 19l3.500-3.500M16 19l-3.500-3.500",
    };
    let weight = if name == "check" { 3.0 } else { 1.7 };
    let hex = Rgb((color.r * 255.0).round() as u8, (color.g * 255.0).round() as u8, (color.b * 255.0).round() as u8).hex();
    let body = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"{hex}\" stroke-width=\"{weight}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{path}\"/></svg>"
    );
    svg(svg::Handle::from_memory(body.into_bytes())).width(size).height(size).into()
}
