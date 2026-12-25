use super::*;
use crate::app::{Effect, Event};
use crate::shortcuts::tests::others;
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
            app.shortcuts_ok[Command::Visible as usize] = false;
            app.engine.is_ready = Some(false);
            app.engine.message = "HTTP 503 ".repeat(8);
            if scale == 2.0 {
                app.engine.is_ready = Some(true);
                app.engine.is_in_trouble = true;
                app.engine.message.clear();
            }
            // All buttons a shortcut can have, or one that is waited for with the longest answer
            app.settings.shortcuts = crate::shortcuts::tests::longest();
            app.handle(Event::Track(Some(Track { title: "很長的歌名".repeat(20), artist: "Somebody".into(), is_playing: true, ..Track::default() })), 0.0);
            let mut panel = Panel { scale, ..everything_open() };
            if scale != 1.0 {
                panel.press(&Msg::Record(Command::Next), &app);
                panel.key_down(&app, ESCAPE, Held { shift: true, ..Held::default() }, false, |_| None);
            }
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

fn name_of(panel: &Panel, msg: &Msg) -> String {
    panel.find(msg).expect("is there").name.clone()
}

fn says(panel: &Panel) -> Vec<String> {
    panel.elements.iter().filter(|e| e.role == Role::Status).map(|e| e.name.trim_end_matches('\u{200b}').to_string()).collect()
}

fn hold(keys: Keys) -> (u16, Held) {
    (keys.code(), keys.held())
}

#[test]
fn a_shortcut_is_chosen_by_pressing_it() {
    let mut app = app("en");
    let mut panel = everything_open();
    let (button, new) = (Msg::Record(Command::Next), others(0));
    let old = Command::Next.default_keys().unwrap();
    panel.update(&app, &mut Squares);
    assert_eq!(name_of(&panel, &button), format!("Next Song: {}", old.label()));
    assert!(!panel.takes_all_keys(true) && says(&panel).is_empty() && panel.find(&Msg::DefaultShortcut(Command::Next)).is_none());

    assert_eq!(panel.press(&button, &app), Request::Nothing);
    panel.update(&app, &mut Squares);
    assert!(panel.takes_all_keys(true));
    assert_eq!(name_of(&panel, &button), format!("Next Song: {}. {}", old.label(), app.t("shortcutPress")), "a screen reader says both");
    assert_eq!(says(&panel), [app.t("shortcutHint")]);

    // Space is still down from pressing the button
    let (space, _) = (Keys::pressed(if cfg!(target_os = "macos") { 49 } else { 0x20 }, new.held()).unwrap().code(), ());
    assert!(panel.wants_key(space, Held::default(), true));
    assert!(panel.key_down(&app, space, Held::default(), true, |_| None).is_none());
    panel.update(&app, &mut Squares);
    assert_eq!(says(&panel), [app.t("shortcutHint")]);

    let (code, held) = hold(new);
    assert!(panel.wants_key(code, held, false));
    let action = panel.key_down(&app, code, held, false, |_| None).unwrap();
    assert_eq!(action, Action::Set(Change::Shortcut(Command::Next, Some(new))));
    app.act(action, 0.0);
    // They would act at once, so nothing is listened for until they are let go
    assert!(panel.recording.is_none() && panel.takes_all_keys(true) && panel.wants_key(code, held, true));
    panel.are_keys_down = false;
    assert!(!panel.takes_all_keys(true) && !panel.wants_key(code, held, true));

    panel.update(&app, &mut Squares);
    assert_eq!(name_of(&panel, &button), format!("Next Song: {}", new.label()));
    assert!(says(&panel).is_empty());
    let Request::Keys(command, keys) = panel.press(&Msg::DefaultShortcut(Command::Next), &app) else { panic!() };
    app.act(panel.choose_keys(&app, command, Ok(keys), |_| None).unwrap(), 0.0);
    assert_eq!(app.settings.shortcuts.get(Command::Next), Some(old));
    let Request::Act(action) = panel.press(&Msg::NoShortcut(Command::Next), &app) else { panic!() };
    app.act(action, 0.0);
    panel.update(&app, &mut Squares);
    assert_eq!((app.settings.shortcuts.get(Command::Next), name_of(&panel, &button)), (None, "Next Song: Not set".into()));
    assert!(panel.find(&Msg::NoShortcut(Command::Next)).is_none() && panel.find(&Msg::DefaultShortcut(Command::Next)).is_some());
    assert_eq!(panel.focus, Some(button), "the button that was pressed is gone");
}

#[test]
fn keys_that_cannot_be_had_change_nothing_and_the_reason_is_told() {
    let app = app("en");
    let mut panel = everything_open();
    let [visible, play] = [Command::Visible, Command::PlayPause].map(|c| c.default_keys().unwrap());
    panel.press(&Msg::Record(Command::PlayPause), &app);
    let plain = (play.code(), Held { shift: true, ..Held::default() });
    let cases = [
        (hold(others(1)), Some(Refused::Taken(others(1))), app.tr("shortcutTakenNow", &[("shortcut", &others(1).label())])),
        (hold(others(1)), Some(Refused::Reserved(others(1))), app.tr("shortcutReserved", &[("shortcut", &others(1).label())])),
        (hold(visible), None, app.tr("shortcutUsedBy", &[("shortcut", &visible.label()), ("command", "Show / Hide Lyrics")])),
        (plain, None, app.tr("shortcutUnusable", &[("hint", &app.t("shortcutHint"))])),
    ];
    for ((code, held), system, text) in cases {
        assert!(panel.key_down(&app, code, held, false, |_| system).is_none());
        panel.update(&app, &mut Squares);
        assert_eq!(says(&panel), [text]);
        assert!(panel.takes_all_keys(true), "the next ones may be better");
    }
    // Its own once more
    assert!(panel.key_down(&app, play.code(), play.held(), false, |_| None).is_some());
    // The default can be taken as well
    panel.choose_keys(&app, Command::Next, Ok(others(2)), |keys| Some(Refused::Taken(keys)));
    panel.update(&app, &mut Squares);
    assert_eq!(says(&panel).len(), 1);
    panel.press(&Msg::Custom, &app);
    panel.update(&app, &mut Squares);
    assert!(says(&panel).is_empty(), "no longer about what the user does");
}

/// The window is told nothing of keys that are the shortcut of another program.
#[test]
fn keys_only_another_program_is_told_of_are_noticed_once() {
    let app = app("en");
    let (theirs, free, reserved) = (Ok(others(0)), Ok(others(1)), Err(Refused::Reserved(others(2))));
    let checks = std::cell::Cell::new(0);
    let check = |keys| { checks.set(checks.get() + 1); (Ok(keys) == theirs).then_some(Refused::Taken(keys)) };
    let look = |panel: &mut Panel, downs: &[Option<Result<Keys, Refused>>]| downs.iter().map(|down| panel.see_keys(*down, false, check)).collect::<Vec<_>>();
    let waiting = |command| {
        let mut panel = everything_open();
        panel.press(&Msg::Record(command), &app);
        panel.see_keys(None, false, |_| None);
        panel
    };
    assert!(!everything_open().see_keys(Some(theirs), true, check) && checks.get() == 0, "nothing is waited for");

    let mut panel = waiting(Command::Next);
    assert_eq!(look(&mut panel, &[Some(theirs), Some(theirs), Some(theirs), None]), [false, true, false, false], "a message may be on its way at first");
    panel.update(&app, &mut Squares);
    assert_eq!(says(&panel), [app.tr("shortcutTakenNow", &[("shortcut", &others(0).label())])]);
    assert_eq!(look(&mut panel, &[Some(free), Some(free), Some(free), None]), [false; 4], "only the window can choose them");
    assert_eq!(look(&mut panel, &[Some(reserved), Some(reserved), Some(reserved), None]), [false, true, false, false]);
    assert_eq!(checks.get(), 2, "once for each time they are pressed");
    // One of those held down is let go a moment before the others
    assert_eq!(look(&mut panel, &[Some(free), Some(free), Some(theirs), Some(theirs), None]), [false; 5]);
    // More are held down one after the other
    assert_eq!(look(&mut panel, &[Some(Err(Refused::Unusable)), Some(Err(Refused::Unusable)), Some(theirs), Some(theirs)]), [false, false, false, true]);

    // The window was told of them, so all is said
    let mut panel = waiting(Command::Next);
    let (code, held) = hold(others(2));
    panel.key_down(&app, code, held, false, |keys| Some(Refused::Reserved(keys)));
    assert_eq!(look(&mut panel, &[Some(reserved), Some(reserved), None, Some(reserved), Some(reserved)]), [false, false, false, false, true]);

    // Those that pressed the button are still down
    let mut panel = everything_open();
    panel.press(&Msg::Record(Command::Next), &app);
    assert_eq!(look(&mut panel, &[Some(reserved), Some(reserved), None, Some(reserved), Some(reserved)]), [false, false, false, false, true]);

    // Gone before the second look, because the other program has come to the front
    let mut panel = waiting(Command::Previous);
    assert!(panel.see_keys(Some(theirs), true, check) && !panel.takes_all_keys(false));
    panel.update(&app, &mut Squares);
    assert_eq!(says(&panel).len(), 1, "the reason stays");
    // Read here, and then on to something else in this window
    let mut panel = waiting(Command::Next);
    look(&mut panel, &[Some(theirs), Some(theirs)]);
    panel.update(&app, &mut Squares);
    assert_eq!(says(&panel).len(), 1);
    panel.move_focus(1);
    assert!(!panel.takes_all_keys(true));
    panel.update(&app, &mut Squares);
    assert!(says(&panel).is_empty());
}

/// Whatever ends it, the shortcuts work again.
#[test]
fn a_shortcut_is_only_waited_for_as_long_as_the_user_is_there() {
    let app = app("en");
    let button = Msg::Record(Command::Visible);
    let ends: [(&str, fn(&mut Panel, &App)); 8] = [
        ("Esc", |p, app| drop(p.key_down(app, ESCAPE, Held::default(), false, |_| None))),
        ("the button again", |p, app| drop(p.press(&Msg::Record(Command::Visible), app))),
        ("another button", |p, app| drop(p.press(&Msg::Toggle(Toggle::MvSync), app))),
        ("closing the part of the window", |p, app| drop(p.press(&Msg::More, app))),
        ("Tab", |p, _| p.move_focus(1)),
        ("a click on something else", |p, _| p.focus = Some(Msg::Slide(Slider::Opacity))),
        ("another window", |p, _| assert!(!p.takes_all_keys(false))),
        ("another window with the keys still down", |p, app| {
            let (code, held) = hold(others(0));
            assert!(p.key_down(app, code, held, false, |_| None).is_some() && p.are_keys_down);
            assert!(!p.takes_all_keys(false));
        }),
    ];
    for (what, end) in ends {
        let mut panel = everything_open();
        panel.press(&button, &app);
        panel.update(&app, &mut Squares);
        assert!(panel.takes_all_keys(true));
        panel.key_down(&app, TAB, Held { control: true, ..Held::default() }, false, |_| None); // cannot be used, which nobody needs to know later
        end(&mut panel, &app);
        assert!(!panel.takes_all_keys(true) && panel.recording.is_none(), "{what}");
        assert!(!panel.wants_key(ESCAPE, Held::default(), false), "{what}");
        panel.focus = Some(button.clone());
        assert!(!panel.takes_all_keys(true), "{what}: coming back does not begin it again");
        panel.update(&app, &mut Squares);
        assert!(says(&panel).is_empty(), "{what}");
    }
    // Another one instead
    let mut panel = everything_open();
    panel.press(&button, &app);
    panel.press(&Msg::Record(Command::Next), &app);
    assert!(panel.takes_all_keys(true) && panel.recording == Some(Command::Next));
    // Tab alone goes on, with others held it is just a key that cannot be used
    assert!(!panel.wants_key(TAB, Held::default(), false) && !panel.wants_key(TAB, Held { shift: true, ..Held::default() }, false));
    assert!(panel.wants_key(TAB, Held { control: true, ..Held::default() }, false));
}

#[test]
fn the_guide_names_the_keys_that_work_now() {
    let guide = |app: &App| {
        let mut panel = Panel::new(true, 1.0);
        panel.update(app, &mut Squares);
        panel.elements.iter().map(|e| e.name.clone()).find(|name| name.contains("YouTube Music")).unwrap()
    };
    for (lang, _) in LANGUAGES {
        let mut app = app(lang);
        let old = Command::Visible.default_keys().unwrap().label();
        assert!(guide(&app).contains(&old), "{lang}");
        app.act(Action::Set(Change::Shortcut(Command::Visible, Some(others(0)))), 0.0);
        assert!(guide(&app).contains(&others(0).label()) && !guide(&app).contains(&old), "{lang}");
        app.shortcuts_ok[Command::Visible as usize] = false;
        let without = guide(&app);
        app.act(Action::Set(Change::Shortcut(Command::Visible, None)), 0.0);
        assert_eq!(guide(&app), without);
        assert!(!without.contains(&others(0).label()) && !without.contains('{') && !without.contains("<strong>"), "{lang}: {without}");
    }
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
            app.shortcuts_ok[Command::Visible as usize] = false;
            app.settings.shortcuts.set(Command::PlayPause, crate::shortcuts::tests::longest().get(Command::PlayPause));
            app.settings.shortcuts.set(Command::Previous, None);
            panel.press(&Msg::Record(Command::Next), &app);
            if lang == "en" {
                panel.key_down(&app, 0, Held::default(), false, |_| None);
            }
            app.settings.visual_style = if lang == "en" { VisualStyle::TransparentText } else { VisualStyle::FrostedPill };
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
