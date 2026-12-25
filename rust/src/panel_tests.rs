use super::*;
use crate::app::{Effect, Event};
use crate::storage::Storage;
use crate::text::tests::Squares;
use crate::types::Track;
use crate::update::{Installer, UpdateInfo};

fn app(lang: &'static str) -> App {
    let mut app = App::new(Storage::nowhere(), "en", 0.0);
    app.settings.language = lang.into();
    app
}

/// The banner says what the button does: there may be no file for this computer.
#[test]
fn without_an_installer_the_banner_talks_about_the_page() {
    let mut app = app("en");
    let texts = |app: &App| {
        let mut panel = everything_open();
        panel.update(app, &mut Squares);
        panel.elements.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
    };
    with_update(&mut app);
    assert!(texts(&app).contains(&app.t("updateBannerSub")) && texts(&app).contains(&app.t("btnUpdateNow")));
    let info = UpdateInfo { has_update: true, latest_version: "9.0.0".into(), installer: None, release_url: String::new() };
    app.handle(Event::UpdateCheck { by: AskedBy::SettingsWindow, result: Ok(info) }, 0.0);
    assert!(texts(&app).contains(&app.t("updateBannerPage")) && texts(&app).contains(&app.t("btnDownloadRelease")));
}

fn with_update(app: &mut App) {
    let installer = Installer { name: "LyricsMarquee-Setup-9.0.0.exe".into(), url: String::new(), size: 1, hash: String::new() };
    let info = UpdateInfo { has_update: true, latest_version: "9.0.0".into(), installer: Some(installer), release_url: String::new() };
    app.handle(Event::UpdateCheck { by: AskedBy::SettingsWindow, result: Ok(info) }, 0.0);
}

fn everything_open() -> Panel {
    Panel { is_custom_open: true, ..Panel::new(false, 1.0) }
}

fn check_layout(panel: &Panel, what: &str) {
    for e in &panel.elements {
        assert!(e.rect.x >= 0.0 && e.rect.right() <= WIDTH * panel.scale && e.rect.bottom() <= panel.height, "{what}: outside: {e:?}");
        if let Some(msg) = &e.msg {
            assert!(!e.name.is_empty() && e.role != Role::Text, "{what}: a screen reader cannot tell what this is: {e:?}");
            assert_eq!(panel.elements.iter().filter(|o| o.msg.as_ref() == Some(msg)).count(), 1, "{what}: {msg:?} is there twice");
        }
    }
    let usable: Vec<&Element> = panel.elements.iter().filter(|e| e.msg.is_some()).collect();
    for (i, a) in usable.iter().enumerate() {
        for b in &usable[i + 1..] {
            let apart = a.rect.right() <= b.rect.x || b.rect.right() <= a.rect.x || a.rect.bottom() <= b.rect.y || b.rect.bottom() <= a.rect.y;
            assert!(apart, "{what}: one on top of the other: {a:?} {b:?}");
        }
    }
}

#[test]
fn nothing_overlaps_or_sticks_out_in_any_language() {
    for (lang, _) in LANGUAGES {
        for scale in [1.0, 1.25, 2.0] {
            let mut app = app(lang);
            app.settings.visual_style = VisualStyle::TransparentText;
            with_update(&mut app);
            app.shortcut_ok = false;
            app.engine.is_ready = Some(false);
            app.engine.message = "HTTP 503 ".repeat(8);
            if scale == 2.0 {
                app.engine.is_ready = Some(true);
                app.engine.is_in_trouble = true;
                app.engine.message.clear();
            }
            app.handle(Event::Track(Some(Track { title: "很長的歌名".repeat(20), artist: "Somebody".into(), is_playing: true, ..Track::default() })), 0.0);
            let mut panel = Panel { scale, ..everything_open() };
            panel.update(&app, &mut crate::testing::letters(lang));
            check_layout(&panel, lang);
        }
    }
}

#[test]
fn no_label_is_cut_off_in_any_language() {
    for (lang, _) in LANGUAGES {
        let mut letters = crate::testing::letters(lang);
        for scale in [1.0, 1.25, 2.0] {
            let mut panel = Panel { scale, ..everything_open() };
            panel.update(&app(lang), &mut letters);
            for e in &panel.elements {
                if let Look::Text { text, font, fit: Fit::Ellipsis(room), .. } = &e.look {
                    let width = letters.size(text, font, Fit::Line).0;
                    assert!(width.ceil() <= room.ceil(), "{lang} {scale}: \"{text}\" needs {width}, there is {room}");
                }
            }
        }
    }
}

/// The settings said "✓ active" however long yt-dlp had got nothing from YouTube.
#[test]
fn a_component_that_gets_nothing_is_not_called_active() {
    let mut app = app("zh-TW");
    app.engine.is_ready = Some(true);
    let mut panel = everything_open();
    let action = if crate::mv_sync::CAN_INSTALL_ENGINE { Action::InstallEngine } else { Action::CopyBrewCommand };
    let mut look = |app: &App| {
        panel.update(app, &mut Squares);
        let says = |key: &str| panel.elements.iter().any(|e| matches!(&e.look, Look::Text { text, .. } if *text == app.t(key)));
        (says("engineReadyBadge"), says("engineTroubleTitle"), panel.elements.iter().any(|e| e.msg == Some(Msg::Act(action.clone()))))
    };
    assert_eq!(look(&app), (true, false, false));
    app.engine.is_in_trouble = true;
    assert_eq!(look(&app), (false, true, true));
}

#[test]
fn what_is_held_down_looks_pressed_until_the_mouse_leaves() {
    let mut app = app("zh-TW");
    with_update(&mut app);
    app.engine.is_ready = Some(false);
    let mut panel = everything_open();
    panel.update(&app, &mut Squares);
    let all: Vec<(Msg, Rect)> = panel.elements.iter().filter(|e| e.is_enabled).filter_map(|e| Some((e.msg.clone()?, e.rect))).collect();
    for (msg, rect) in all {
        let picture = |panel: &mut Panel| {
            let (width, height) = (WIDTH as usize, rect.height as usize + 20);
            let mut pixels = vec![0; width * height];
            panel.draw(&mut Canvas { width, height, pixels: &mut pixels }, rect.y - 10.0, &mut Squares);
            pixels
        };
        let away = picture(&mut panel);
        panel.hover = Some(msg.clone());
        let over = picture(&mut panel);
        panel.pressed = Some(msg.clone());
        let down = picture(&mut panel);
        assert!(down != over && down != away, "{msg:?} does not look pressed");
        panel.hover = None;
        let outside = picture(&mut panel);
        if matches!(msg, Msg::Slide(_)) {
            assert!(outside == down, "{msg:?} still follows the mouse");
        } else {
            assert!(outside == away, "{msg:?} still looks pressed, but letting go here does nothing");
        }
        panel.pressed = None;
    }
}

/// Presses everything there is, one after the other, and looks at what became of it.
#[test]
fn every_part_does_something_and_can_be_reached_with_the_keyboard() {
    let mut app = app("zh-TW");
    with_update(&mut app);
    app.engine.is_ready = Some(false);
    let mut panel = everything_open();
    panel.update(&app, &mut Squares);
    let all: Vec<Msg> = panel.elements.iter().filter_map(|e| e.msg.clone()).collect();
    assert!(all.len() > 45, "{}", all.len());
    for msg in &all {
        panel.move_focus(1);
        assert_eq!(panel.focus.as_ref(), Some(msg));
    }
    panel.move_focus(1);
    assert_eq!(panel.focus.as_ref(), all.first(), "starts again at the top");
    panel.move_focus(-1);
    assert_eq!(panel.focus.as_ref(), all.last());

    for msg in &all {
        let (before, settings) = (panel.elements.clone(), app.settings.to_object());
        app.take_effects();
        let request = panel.press(msg, &app);
        if let Some(action) = panel.take_draft() {
            app.act(action, 1.0);
        }
        if let Request::Act(action) = &request {
            app.act(action.clone(), 1.0);
        }
        let is_changed = app.settings.to_object() != settings || !app.take_effects().is_empty() || panel.update(&app, &mut Squares);
        let is_already_so = before.iter().any(|e| e.msg.as_ref() == Some(msg) && e.role == Role::Radio(true));
        let is_for_the_window = matches!(request, Request::PickColor(_) | Request::PickFont | Request::Close) || matches!(msg, Msg::Slide(_) | Msg::ResetLook);
        assert!(is_changed || is_already_so || is_for_the_window, "{msg:?} does nothing");
        if matches!(msg, Msg::More | Msg::Custom) {
            panel.press(msg, &app); // open again
        }
        panel.update(&app, &mut Squares);
    }
}

#[test]
fn a_part_that_is_switched_off_cannot_be_clicked() {
    let mut app = app("zh-TW");
    app.act(Action::Set(Change::Style(VisualStyle::TransparentText)), 1.0); // no background, so nothing to set for one
    let mut panel = everything_open();
    panel.update(&app, &mut Squares);
    let middle = |msg: &Msg| panel.find(msg).map(|e| (e.is_enabled, e.rect.x + e.rect.width / 2.0, e.rect.y + e.rect.height / 2.0)).unwrap();
    for (msg, is_enabled) in [(Msg::PickColor(0), true), (Msg::PickColor(3), false), (Msg::Slide(Slider::Opacity), false)] {
        let (enabled, x, y) = middle(&msg);
        assert_eq!((enabled, panel.at(x, y).and_then(|e| e.msg.as_ref()) == Some(&msg)), (is_enabled, is_enabled), "{msg:?}");
    }
}

#[test]
fn the_first_window_shows_only_what_is_needed() {
    let app = app("zh-TW");
    let mut panel = Panel::new(true, 1.0);
    panel.update(&app, &mut Squares);
    let small = panel.height;
    let usable: Vec<Msg> = panel.elements.iter().filter_map(|e| e.msg.clone()).collect();
    assert_eq!(usable, [Msg::Close, Msg::More]);
    panel.press(&Msg::More, &app);
    assert!(panel.update(&app, &mut Squares) && panel.height > small * 2.0);
}

#[test]
fn a_switch_shows_what_the_program_does_not_what_was_pressed() {
    let mut app = app("zh-TW");
    let mut panel = everything_open();
    let is_on = |panel: &Panel| panel.find(&Msg::Toggle(Toggle::AutoLaunch)).unwrap().role == Role::Check(true);
    panel.update(&app, &mut Squares);
    let Request::Act(action) = panel.press(&Msg::Toggle(Toggle::AutoLaunch), &app) else { panic!() };
    app.act(action, 0.0);
    assert!(app.take_effects().iter().any(|e| matches!(e, Effect::SetAutoLaunch(true))));
    panel.update(&app, &mut Squares);
    assert!(!is_on(&panel), "Windows may have refused");
    app.auto_launch = true;
    panel.update(&app, &mut Squares);
    assert!(is_on(&panel));
}

#[test]
fn the_look_is_changed_here_first_and_then_written_once() {
    let mut app = app("zh-TW");
    let mut panel = everything_open();
    panel.set_color(&app, 0, Rgb(1, 2, 3));
    panel.slide(&app, Slider::Opacity, 0.301);
    panel.slide(&app, Slider::Radius, 7.0);
    panel.step(&app, Slider::Radius, -1.0);
    panel.set_font(&app, "Arial".into());
    assert_eq!(app.settings.appearance, Appearance::default());
    app.act(panel.take_draft().unwrap(), 0.0);
    let look = &app.settings.appearance;
    assert_eq!((look.active, look.radius, look.font_family.as_str(), app.settings.opacity), (Rgb(1, 2, 3), MAX_RADIUS - 1.0, "Arial", 0.3));
    assert!(panel.take_draft().is_none());
    panel.press(&Msg::ResetLook, &app);
    app.act(panel.take_draft().unwrap(), 0.0);
    assert_eq!((app.settings.appearance.clone(), app.settings.opacity), (Appearance::default(), 0.84));
}

#[test]
fn strong_words_are_found() {
    assert_eq!(strong_parts("<strong>a：</strong>bc<strong>d</strong>"), ("a：bcd".into(), vec![0, 0, 2, 2, 1, 0]));
    assert_eq!(strong_parts("x"), ("x".into(), vec![0, 1]));
}

/// Not a check: pictures to look at. `SHOTS=folder cargo test --lib panel::tests::shots -- --ignored`
#[test]
#[ignore]
fn shots() {
    let dir = std::env::var("SHOTS").expect("SHOTS is a folder");
    for (name, lang, scale, is_first) in [("panel-first", "zh-TW", 1.25, true), ("panel-all", "zh-TW", 1.25, false), ("panel-en", "en", 1.0, false)] {
        let mut letters = crate::testing::letters(lang);
        let mut app = app(lang);
        let mut panel = if is_first { Panel::new(true, scale) } else { Panel { scale, ..everything_open() } };
        if !is_first {
            with_update(&mut app);
            app.shortcut_ok = false;
            app.settings.visual_style = if lang == "en" { VisualStyle::TransparentText } else { VisualStyle::FrostedPill };
            panel.focus = Some(Msg::Toggle(Toggle::SmartHide));
            panel.shows_focus = true;
        }
        app.engine.is_ready = Some(!is_first);
        app.engine.is_in_trouble = !is_first;
        panel.hover = Some(match name { "panel-first" => Msg::Close, "panel-all" => Msg::Toggle(Toggle::MvSync), _ => Msg::PickFont });
        panel.pressed = panel.hover.clone();
        panel.update(&app, &mut letters);
        let (w, h) = ((WIDTH * scale) as usize, panel.height as usize);
        let mut pixels = vec![0; w * h];
        panel.draw(&mut Canvas { width: w, height: h, pixels: &mut pixels }, 0.0, &mut letters);
        std::fs::write(format!("{dir}/{name}.png"), crate::paint::png(w, h, &pixels)).unwrap();
    }
}
