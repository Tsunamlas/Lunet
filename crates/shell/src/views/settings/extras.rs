//! Each tool is indexed by Settings search, independently of other switches.
use super::tools::feature;
use super::*;
use crate::extras::{act, Command};
use lunet_core::tools::Feature as F;

pub(super) fn controls(l: &mut List, p: Page) {
    if matches!(p, Page::Bar | Page::Home | Page::Tray | Page::General | Page::Alerts | Page::Ai | Page::About | Page::Apps | Page::Look) {
        l.section(tr("See what is new"));
    }
    match p {
        Page::Bar => {
            if feature(l, F::UnderBar, "Click beneath the bar", "") {
                underbar(l);
            }
            if feature(l, F::UndoMove, "Undo icon moves", "") {
                undomove(l);
            }
            if feature(l, F::Explain, "Explain hidden widgets", "") {
                explain(l);
            }
        }
        Page::Home => {
            if feature(l, F::FileShelf, "File shelf", "") {
                fileshelf(l);
            }
            if feature(l, F::Vocabulary, "Personal dictation dictionary", "") {
                vocabulary(l);
            }
        }
        Page::Tray => {
            if feature(l, F::Rebind, "Replace missing tray icons", "") {
                rebind(l);
            }
            if feature(l, F::Mixes, "Audio profiles", "") {
                mixes(l);
            }
        }
        Page::General => {
            if feature(l, F::TryFirst, "Offer a trial on first launch", "") {
                tryfirst(l);
            }
            if feature(l, F::Scenes, "Work, gaming and streaming modes", "") {
                scenes(l);
            }
        }
        Page::Alerts => {
            if feature(l, F::Digest, "After games and focus", "") {
                digest(l);
            }
        }
        Page::Ai => {
            if feature(l, F::Budgets, "Daily cost alerts", "") {
                budgets(l);
            }
        }
        Page::About => {
            if feature(l, F::Peaks, "Analyse CPU peaks", "") {
                peaks(l);
            }
        }
        Page::Apps => {
            if feature(l, F::LivePin, "Pin a live preview", "") {
                livepin(l);
            }
        }
        Page::Look => {
            if feature(l, F::Collapse, "Widget priorities", "") {
                collapse(l);
            }
            if feature(l, F::ThemeCard, "Theme preview cards", "") {
                themecard(l);
            }
        }
        _ => {}
    }
    if p == Page::General && l.ui.st.extra.more.trial {
        l.button(tr("Try Lunet"), "", tr("Exit trial"), act(Command::Trial(false)));
    }
}
fn tryfirst(l: &mut List) {
    if !l.ui.st.extra.more.trial {
        l.button(tr("Try alongside Windows"), "", tr("Try Lunet"), act(Command::Trial(true)));
    }
}
fn undomove(l: &mut List) {
    for redo in [false, true] {
        if l.ui.st.extra.more.moves.can(redo) {
            l.button(tr("Icon order"), if redo { "Ctrl + Y" } else { "Ctrl + Z" }, if redo { tr("Redo") } else { tr("Undo") }, act(Command::Undo(redo)));
        }
    }
}
fn rebind(l: &mut List) {
    l.button(tr("Taskbar icons"), tr("Replace missing tray icons"), tr("Edit icons"), Act::Open(What::Quick(Quick::Tray)));
    if !l.ui.st.on(F::UndoMove) {
        undomove(l);
    }
}
fn explain(l: &mut List) {
    let st = l.ui.st;
    let id = l.ui.ctx.monitor;
    if st.on(F::Collapse) {
        for i in crate::extras::width::WIDGETS {
            if l.ui.ctx.fit.overflow(i) {
                l.button(island_name(i), tr("Widget priorities"), tr("Menu"), Act::Open(What::Menu(Menu::Widgets)));
            }
        }
    }
    for &i in Island::ALL {
        if !i.fixed() && i != Island::Tray && !st.cfg.bar.order.contains(&i) {
            l.button(
                island_name(i),
                tr("Hidden from the bar"),
                tr("Show"),
                Act::Set(Rc::new(move |c| {
                    if !c.bar.order.contains(&i) {
                        c.bar.toggle_widget(i)
                    }
                })),
            );
        }
    }
    if let Some((app, rule)) = st.active_rule_entry(id) {
        for &i in &rule.hidden {
            let k = app.clone();
            let title = if st.private_mode() { tr("Apps and windows").into() } else { st.app_name(app) };
            l.button(
                island_name(i),
                &title,
                tr("Show"),
                Act::Set(Rc::new(move |c| {
                    if let Some(r) = c.tools.rules.get_mut(&k) {
                        r.hidden.retain(|a| *a != i)
                    }
                })),
            );
        }
    }
    if let (Some(rule), Some(m)) = (st.display_rule(id), st.extra.monitors.iter().find(|m| m.id == id)) {
        for &i in &rule.hidden {
            let k = m.name.clone();
            l.button(
                island_name(i),
                &format!("{} · {}", tr("Per-display settings"), m.name),
                tr("Show"),
                Act::Set(Rc::new(move |c| {
                    if let Some(r) = c.tools.displays.get_mut(&k) {
                        r.hidden.retain(|a| *a != i)
                    }
                })),
            );
        }
    }
    if st.battery_layout() {
        for &i in &st.cfg.tools.on_battery_hide {
            l.button(island_name(i), tr("Battery profile"), tr("Show"), Act::Set(Rc::new(move |c| c.tools.on_battery_hide.retain(|a| *a != i))));
        }
    }
    if let Some((m, mode)) = st.extra.more.scene.index.zip(st.active_mode()) {
        for &i in &mode.hidden {
            l.button(island_name(i), crate::extras::modes()[m], tr("Show"), Act::Set(Rc::new(move |c| c.tools.extras.modes[m].hidden.retain(|x| *x != i))));
        }
    }
    if st.cfg.bar.hide != Hide::Never {
        l.button(tr("Hide by itself"), "", tr("Never"), Act::Set(Rc::new(|c| c.bar.hide = Hide::Never)));
    }
    if st.cfg.bar.order.contains(&Island::Pill) && st.pill() == Pill::Idle {
        l.note(&format!("{} · {}", tr("Player"), tr("Nothing to show yet")));
    }
}
fn underbar(l: &mut List) {
    let st = l.ui.st;
    if st.cfg.bar.continuous {
        l.toggle(tr("Full-width bar"), tr("Turn off to split the bar into floating groups"), true, |c| c.bar.continuous = false);
        return;
    }
    l.switch("Ctrl + Alt + Space", tr("Click or drag once. Esc cancels."), st.cfg.tools.extras.shortcut, Act::Set(Rc::new(|c| c.tools.extras.shortcut = !c.tools.extras.shortcut)));
    if st.extra.more.key.unavailable {
        l.note(tr("This shortcut is already in use."));
    }
}
fn fileshelf(l: &mut List) {
    if l.ui.st.private_mode() {
        l.note(tr("Streamer mode"));
        return;
    }
    l.button(tr("File shelf"), tr("Drag files to the player. The clipboard stays unchanged."), tr("Open"), crate::views::deck::Deck::Shelf.open());
    let st = l.ui.st;
    l.toggle(tr("Shake while dragging"), "", !st.cfg.tools.extras.disable_shake, |c| c.tools.extras.disable_shake ^= true);
    use crate::extras::shelf;
    for (i,key) in shelf::OPTIONS.iter().copied().enumerate() {
        l.switch(tr(key),"",st.shelf_on(i),Act::Set(std::rc::Rc::new(move|c|{
            let set=&mut c.tools.extras.shelf_options;
            if !set.remove(key){set.insert(key.into());}
        })));
    }
    let enabled = !st.cfg.tools.extras.disable_shelf_key;
    let label = st.shelf_label();
    l.toggle(tr("Shortcuts"), &label, enabled, |c| c.tools.extras.disable_shelf_key ^= true);
    if enabled {
        let editing = st.extra.more.recording_shelf;
        l.button(&label, if editing { "Ctrl / Alt + A–Z, 0–9, F1–F11, Space" } else { tr("File shelf") }, if editing { tr("Cancel") } else { tr("Edit") }, act(Command::RecordShelf));
        if st.cfg.tools.extras.shelf_key.is_some() {
            l.button(tr("Reset"), "Ctrl + Shift + Space", tr("Reset"), act(Command::ResetShelf));
        }
        if st.extra.more.shelf_key.unavailable || st.extra.more.shelf_conflict {
            l.note(tr("This shortcut is already in use."));
        }
    }
}
fn mixes(l: &mut List) {
    let st = l.ui.st;
    if st.private_mode() {
        l.note(tr("Streamer mode"));
        return;
    }
    let output = st.sound.devices.iter().find(|d| d.id == st.sound.device).map_or("", |d| d.name.as_str());
    l.button(tr("Volume mixer"), output, tr("Open"), Act::Open(What::Quick(Quick::Sound)));
    if !st.sound.active_mix.is_empty() {
        l.button(&st.sound.active_mix, "", tr("Restore"), act(Command::ApplyMix(None)));
    }
    for (i, m) in st.cfg.tools.extras.mixes.iter().enumerate() {
        tools::remove(l, &m.name, act(Command::ApplyMix(Some(i))), act(Command::RemoveMix(i)));
    }
    l.section(tr("Choose apps"));
    if !st.sound.sessions.iter().any(|s| !s.exe.is_empty()) {
        l.note(tr("No audio session"));
    }
    let editor = &st.extra.more.mix;
    for s in st.sound.sessions.iter().filter(|s| !s.exe.is_empty()) {
        l.switch(&st.app_name(&s.exe), &format!("{:.0}%", s.volume * 100.), !editor.excluded.contains(&s.exe), act(Command::Exclude(s.exe.clone())));
    }
    l.switch(tr("Only on this audio device"), output, editor.linked, act(Command::LinkMix));
    tools::name_and_save(l, tr("Save mix"), Field::MixName, act(Command::SaveMix));
}
fn vocabulary(l: &mut List) {
    if l.ui.st.private_mode() {
        l.note(tr("Streamer mode"));
        return;
    }
    let lang = l.ui.st.cfg.tools.speech_language.code();
    l.field(tr("Recognised phrase"), lang, Field::WordFrom, "");
    l.field(tr("Replace with"), "", Field::WordTo, "");
    l.button("TinyASR", lang, tr("Save"), act(Command::SaveWord));
    for (i, w) in l.ui.st.cfg.tools.extras.words.iter().enumerate().filter(|(_, w)| w.lang == lang) {
        l.button(&w.from, &w.to, tr("Remove"), act(Command::ForgetWord(i)));
    }
}
fn digest(l: &mut List) {
    let st = l.ui.st;
    if st.private_mode() {
        l.note(tr("Streamer mode"));
    } else if st.notes_denied {
        l.note(tr("Windows is not sharing notifications"));
    } else if !st.cfg.reads_notifications() {
        l.note(tr("Nothing is read"));
    } else {
        l.button(tr("While you were away"), &format!("{} · {}", tr("Notifications"), st.extra.more.digest.len()), tr("Open"), crate::views::deck::Deck::Digest.open());
    }
    if !st.cfg.alerts.in_pill {
        l.button(tr("Bar notifications"), tr("New notifications appear to the right of the clock"), tr("On"), Act::Set(Rc::new(|c| c.alerts.in_pill = true)));
    }
}
fn budgets(l: &mut List) {
    use crate::{jobs::Provider, views::widgets::amount};
    let st = l.ui.st;
    if st.private_mode() {
        l.note(tr("Streamer mode"));
        return;
    }
    let currency = st.cfg.ai.currency.as_str();
    l.button("CodeBurn", tr("Estimate only. Alerts at 80% and 100%. Set 0 to turn off."), tr("Refresh"), act(Command::RefreshBudget));
    for p in [Provider::Codex, Provider::Claude] {
        let i = p.slot();
        let n = st.budget(p);
        let hint = if n == 0 { tr("Off").to_owned() } else { format!("${}", amount(f64::from(n) / 100.)) };
        l.field(p.label(), "USD", Field::Daily(i), &hint);
        let data = st.lifetime.data(p);
        let mut status = if data.loading {
            tr("Refreshing…").to_owned()
        } else if n == 0 {
            tr("Off").to_owned()
        } else {
            tr("Data is out of date").to_owned()
        };
        if let Some((_, day, _)) = data.recent.filter(|x| x.0 == st.today() && !data.failed && n > 0) {
            let at = st.clock(lunet_core::date::minutes(lunet_platform::util::to_local(data.measured.unwrap_or(0))));
            let local =
                st.lifetime.rate.as_ref().and_then(|table| table.quote(currency)).filter(|_| currency != "USD").map(|(rate, _)| format!(" ≈ {} {currency}", amount(day * rate))).unwrap_or_default();
            status = format!("CodeBurn · {at} · ${}{local} / {hint}", amount(day));
            if data.measured.is_none_or(|t| lunet_platform::util::now() - t > 900) {
                status = format!("{} · {status}", tr("Data is out of date"));
            }
        }
        l.button(tr("Today"), &status, tr("Save"), act(Command::Budget(i)));
    }
}
fn peaks(l: &mut List) {
    let st = l.ui.st;
    l.button(tr("Analyse CPU peaks"), tr("Local measurements only"), tr("Measure again"), act(Command::Retest));
    let Some(p) = st.extra.history.compare() else {
        l.note(tr("Not enough recent data"));
        return;
    };
    let t = st.clock(lunet_core::date::minutes(lunet_platform::util::to_local(p.at)));
    l.note(&format!("{t}   ·   CPU   {:.2}% → {:.2}%    ·    {}  {} ms", p.baseline, p.cpu, tr("Longest event"), p.wait_ms));
    let line = p.timeline.iter().map(|&(at, v)| if at == p.at { format!("[{v:.2}]") } else { format!("{v:.2}") }).collect::<Vec<_>>().join("   ");
    l.note(&format!("CPU %    {line}"));
    if p.cpu - p.baseline < 0.05 || p.panel.is_none() && p.worker.is_none() {
        l.note(tr("No clear spike"));
        return;
    }
    if let Some((worker, delta)) = p.worker {
        l.note(&format!("{worker}    ·    CPU   +{delta:.2} {}", tr("percentage points")));
    }
    if let Some((i, delta)) = p.panel {
        let label = [tr("All panels"), tr("System tray"), tr("Apps"), tr("Player"), tr("Start"), tr("Settings"), tr("Other")][i];
        l.note(&format!("{label}    ·    +{delta:.1} ms/s    ·    {}", tr("Redraws per second · average draw time")));
    }
    l.note(tr("These changes happened at the same time. The cause is unconfirmed."));
}
fn scenes(l: &mut List) {
    let st = l.ui.st;
    let session = &st.extra.more.scene;
    let i = session.editing;
    let m = &st.cfg.tools.extras.modes[i];
    let modes = crate::extras::modes();
    let items = modes.iter().enumerate().map(|(n, name)| (name.to_string(), n == i, act(Command::EditMode(n)))).collect::<Vec<_>>();
    l.choose(tr("Mode"), "", &items);
    if let Some(cur) = session.index {
        l.button(modes[cur], "", tr("Stop"), act(Command::Mode(None)));
    }
    l.button(modes[i], "", tr("Apply"), act(Command::Mode(Some(i))));
    l.switch(tr("Streamer mode"), tr("Hide private content in Lunet"), m.private, Act::Set(Rc::new(move |c| c.tools.extras.modes[i].private ^= true)));
    for (audio, f, title, value) in [(false, F::Spaces, tr("Workspaces"), &m.workspace), (true, F::Mixes, tr("Audio profiles"), &m.mix)] {
        if !st.on(f) {
            l.button(title, tr("Off"), tr("On"), Act::Set(Rc::new(move |c| c.tools.enable(f, true))));
            continue;
        }
        let summary = if st.private_mode() {
            tr("Streamer mode")
        } else if value.is_empty() {
            tr("Off")
        } else {
            value
        };
        l.button(title, summary, tr("Choose"), act(Command::ModeList(audio)));
        if session.list != Some(audio) || st.private_mode() {
            continue;
        }
        l.button(title, "", tr("Off"), act(Command::ModeLink(i, audio, String::new())));
        let all: Vec<_> = if audio { st.cfg.tools.extras.mixes.iter().map(|m| &m.name).collect() } else { st.cfg.tools.spaces.iter().map(|w| &w.name).collect() };
        if all.is_empty() {
            l.button(tr("Nothing to show yet"), "", tr("Settings"), Act::Open(What::Settings(if audio { Page::Tray } else { Page::Apps })));
        }
        for name in all {
            l.button(name, "", tr("Choose"), act(Command::ModeLink(i, audio, name.clone())));
        }
    }
    l.section(tr("Hide from the bar"));
    for &widget in Island::ALL.iter().filter(|w| !matches!(w, Island::Apps | Island::Status | Island::ShowDesktop)) {
        l.switch(
            island_name(widget),
            modes[i],
            m.hidden.contains(&widget),
            Act::Set(Rc::new(move |c| {
                let hidden = &mut c.tools.extras.modes[i].hidden;
                if hidden.contains(&widget) {
                    hidden.retain(|v| *v != widget)
                } else {
                    hidden.push(widget)
                }
            })),
        );
    }
}
fn collapse(l: &mut List) {
    use crate::extras::width::WIDGETS;
    let st = l.ui.st;
    let chosen = st.extra.more.edit_display.unwrap_or(l.ui.ctx.monitor);
    let monitor = st.extra.monitors.iter().find(|m| m.id == chosen).or_else(|| st.extra.monitors.iter().find(|m| m.id == l.ui.ctx.monitor));
    if st.extra.monitors.len() > 1 {
        for m in &st.extra.monitors {
            l.button(
                &format!("{} × {} · {}%", m.w, m.h, (m.scale * 100.).round()),
                &m.name,
                if monitor.is_some_and(|x| x.id == m.id) { tr("Selected") } else { tr("Choose") },
                act(Command::Screen(m.id)),
            );
        }
    }
    let key = monitor.map_or("", |m| m.name.as_str());
    let id = monitor.map_or(l.ui.ctx.monitor, |m| m.id);
    let opts = st.priority(id);
    let mut ctx = l.ui.ctx;
    ctx.monitor = id;
    ctx.fit = Default::default();
    let actual = monitor.map_or(ctx.w, |m| m.w as f32 / (m.scale * st.bar_factor(m)));
    let max = actual.max(2560.);
    let width = st.extra.more.test_width.map_or(actual, |v| 480. + (max - 480.) * v);
    ctx.w = width.round();
    if let Some(q) = l.row(tr("Test width"), tr("Preview only"), 274.) {
        l.ui.slider(rect(q.right() - 255., q.cy() - 14., 165., 28.), (width - 480.) / (max - 480.), None, tr("Test width"), Slide::Width);
        l.ui.button(rect(q.right() - 82., q.cy() - 16., 82., 32.), None, &format!("{width:.0}"), Kind::Normal, act(Command::RealWidth)).tip = Some(tr("Reset").into());
    }
    if let Some(q) = l.row(tr("Taskbar"), "", 340.) {
        let blocks = crate::layout::islands(st, l.ui.p.shared(), &mut ctx, None);
        let r = rect(q.right() - 330., q.cy() - 11., 330., 22.);
        l.ui.p.fill(r, 7., l.ui.c.well);
        for (i, b) in blocks {
            let block = rect(r.x + b.x * r.w / width, r.y + 3., (b.w * r.w / width - 1.).max(1.), r.h - 6.);
            l.ui.p.fill(
                block,
                3.,
                if i == Island::Apps {
                    l.ui.c.accent
                } else if ctx.fit.compact(i) {
                    l.ui.c.text
                } else {
                    l.ui.c.faint
                },
            );
        }
    }
    for widget in WIDGETS {
        let selected = if opts.is_some_and(|p| p.overflow.contains(&widget)) {
            2
        } else if opts.is_some_and(|p| p.compact.contains(&widget)) {
            1
        } else {
            0
        };
        let labels = [tr("Keep visible"), tr("Shrink"), tr("To menu")];
        let items = labels
            .iter()
            .enumerate()
            .map(|(n, title)| {
                let key = key.to_owned();
                (
                    title.to_string(),
                    n == selected,
                    Act::Set(Rc::new(move |c| {
                        let p = c.tools.extras.priorities.entry(key.clone()).or_default();
                        p.compact.retain(|w| *w != widget);
                        p.overflow.retain(|w| *w != widget);
                        if n == 1 {
                            p.compact.push(widget)
                        } else if n == 2 {
                            p.overflow.push(widget)
                        }
                    })),
                )
            })
            .collect::<Vec<_>>();
        let hint = if ctx.fit.overflow(widget) {
            tr("Menu")
        } else if ctx.fit.compact(widget) {
            tr("Shrink")
        } else {
            ""
        };
        let name = if widget == Island::Pill { tr("Player") } else { island_name(widget) };
        let title = if hint.is_empty() { name.to_string() } else { format!("{name} · {hint}") };
        l.choose(&title, "", &items);
    }
    l.button(tr("Widgets"), "", tr("Open"), Act::Open(What::Menu(Menu::Widgets)));
}
fn livepin(l: &mut List) {
    l.note(tr("Use the pin in a window preview. Click the preview to open its source."));
    if l.ui.st.extra.more.pin.is_some() {
        l.button(tr("Window previews"), "", tr("Unpin"), act(Command::Pin(0)));
    }
}
fn themecard(l: &mut List) {
    l.button(tr("Current style"), "PNG · 2400 × 720", tr("Save preview"), act(Command::Card(None)));
    if !l.ui.st.on(F::Themes) {
        l.button(tr("Saved themes"), tr("Import appearance"), tr("On"), crate::tools::action(crate::tools::Action::Feature(F::Themes)));
        if l.ui.st.extra.theme_wait {
            l.note(tr("Working…"));
        }
    }
}
