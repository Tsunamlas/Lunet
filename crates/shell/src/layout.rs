//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::{Ctx, Density};
use crate::views::bar;
use lunet_compose::painter::Shared;
use lunet_core::config::{AppSpacing, Edge, Island};
use lunet_core::layout::{fit_apps, grow, row, Item, Placed};
use lunet_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;
pub fn strip_height(st: &State) -> f32 {
    if st.cfg.bar.continuous {
        bar::PILL_H
    } else {
        STRIP
    }
}

/// Shared integer height for the Windows work area, visual, and pointer bounds.
pub fn strip_px(st: &State, scale: f32) -> i32 {
    (strip_height(st) * scale).round().max(1.0) as i32
}

/// Carrier clip in physical monitor pixels. Clip the entire composition, so the
/// host backdrop and blur kernel cannot leave a second edge outside the bar.
pub fn strip_insets(st: &State, scale: f32, monitor_h: i32) -> (i32, i32) {
    let outside = (monitor_h - strip_px(st, scale)).max(0);
    if st.cfg.bar.edge == Edge::Bottom { (outside, 0) } else { (0, outside) }
}

/// Align each end with the desktop. Only move the app group off centre if a
/// widget or a live notification would collide with it. Keep the configured
/// order so dragging a widget across Apps changes which side it belongs to.
fn edge_row(items: &[Item<Island>], width: f32, gap: f32, right_bound: f32) -> Vec<Placed<Island>> {
    let mut out = row(items, width, gap);
    let Some(mid) = out.iter().position(|p| p.kind == Island::Apps) else { return out };
    let mut left = MARGIN;
    for p in &mut out[..mid] {
        p.x = left;
        left += p.w + gap;
    }
    let mut right = (right_bound - MARGIN).floor();
    for p in out[mid + 1..].iter_mut().rev() {
        right -= p.w;
        p.x = right;
        right -= gap;
    }
    let apps = &mut out[mid];
    apps.x = ((width - apps.w) / 2.0).round().clamp(left, (right - apps.w).max(left));
    out
}

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    with_peek(st, sh, ctx, grown, st.cfg.bar.backgrounds[0].peek)
}

/// The setting for the current monitor can hide the desktop target for just this scene.
pub fn with_peek(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>, peek: bool) -> Vec<(Island, Rect)> {
    let hidden = st.hidden_widgets(ctx.monitor);
    let previous=std::mem::take(&mut ctx.fit);
    let priorities=st.priority(ctx.monitor);
    let mut filtered: Vec<_> = st.cfg.bar.order.iter().copied().filter(|k| !hidden.contains(k) || grown.is_some_and(|v| v.0 == *k)).collect();
    let drag = crate::icon_order::active(st, ctx.monitor, false);
    let anchors = &st.cfg.tools.icon_anchors;
    if !anchors.is_empty() || drag.is_some() {
        // The desktop button is placed separately, so its anchor is always the
        // trailing edge, even if the user has hidden that button.
        let used = |kind| drag.and_then(|d| d.anchor) == Some(kind) || anchors.values().any(|i| *i == kind);
        for at in (0..filtered.len()).rev() {
            let kind = filtered[at];
            if kind != Island::ShowDesktop && used(kind) {
                filtered.insert(at, crate::icon_order::lane(kind));
            }
        }
        if used(Island::ShowDesktop) {
            filtered.push(crate::icon_order::lane(Island::ShowDesktop));
        }
    }
    let order = &filtered;
    let wide = st.cfg.bar.continuous;
    let gap = if st.on(lunet_core::tools::Feature::Style){st.cfg.tools.shape.gap as f32} else if wide { 2.0 } else { GAP };
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    // Keep the saved order intact. A keyboard-opened embedded panel still
    // needs an anchor, even when the resting Home button is hidden.
    let hide_home = !st.cfg.bar.show_home && !matches!(grown, Some((Island::Pill, _)))
        && st.pill() == crate::state::Pill::Idle;
    // Measure the real widgets (including media and tray pins) before choosing
    // the spacing. Try tighter layouts before moving any app to the overflow.
    use Density::*;
    let steps: &[Density] = match st.cfg.bar.app_spacing {
        AppSpacing::Roomy => &[Regular],
        AppSpacing::Compact => &[Compact, Minimal],
        AppSpacing::Auto => &[Regular, Close, Compact, Minimal],
    };
    ctx.codex_shortcut = order.contains(&Island::Ai) && bar::codex_shortcut(st);
    let mut n = st.tasks_on(ctx.monitor, ctx.codex_shortcut).len();
    let mut items: Vec<Item<Island>> = Vec::with_capacity(order.len());
    // Pins and system controls share one ordered list. The split between
    // their input surfaces is an implementation detail on a continuous bar.
    let tray_seam = |items: &[Item<Island>]| {
        if !wide || matches!(grown, Some((Island::Status | Island::Tray, _))) { return None; }
        items.windows(2).position(|p| matches!((p[0].kind, p[1].kind),
            (Island::Status, Island::Tray) | (Island::Tray, Island::Status)))
    };
    let available = |items: &[Item<Island>]| {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + gap).sum();
        ctx.w.floor() - MARGIN * 2.0 - others + if tray_seam(items).is_some() { gap } else { 0. }
    };
    let base = |ctx| 10.0 + bar::slot(ctx);
    for &density in steps {
        if density != Close {
            items.clear();
            ctx.density = density;
            for &kind in order {
                if kind == Island::ShowDesktop && !peek || kind == Island::Pill && hide_home { continue; }
                let w = if kind == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, kind).0 };
                if !matches!(kind, Island::Tray | Island::Controls(_)) || w > 0.0 {
                    items.push(Item { kind, w });
                }
            }
        } else {
            // This step only changes the spacing between app buttons.
            ctx.density = density;
        }
        if base(*ctx) + n as f32 * bar::slot(*ctx) <= available(&items) {
            break;
        }
    }
    let slot = bar::slot(*ctx);
    let least = base(*ctx);
    if let Some(priority)=priorities{
        // First shorten the requested blocks, then put the nominated items
        // in the keyboard-accessible Widgets menu. Never move an open panel.
        let eligible=|kind|st.size_candidate(kind)&&grown.is_none_or(|g|g.0!=kind);
        for &kind in priority.compact.iter().filter(|k|eligible(**k)){
            if available(&items)>=least+n as f32*slot+previous.margin(kind){continue}
            let Some(item)=items.iter_mut().find(|p|p.kind==kind)else{continue};
            let mut trial=*ctx;
            trial.fit.shorten(kind);
            let w=bar::size(st,sh,trial,kind).0;
            if w<item.w{item.w=w;ctx.fit=trial.fit;}
        }
        for &kind in priority.overflow.iter().filter(|k|eligible(**k)){
            if available(&items)>=least+n as f32*slot+previous.margin(kind){continue}
            if !items.iter().any(|p|p.kind==kind){continue}
            items.retain(|p|p.kind!=kind);ctx.fit.remove(kind);
            if kind==Island::Ai&&ctx.codex_shortcut{
                ctx.codex_shortcut=false;n=st.tasks_on(ctx.monitor,false).len();
            }
        }
    }
    loop {
        let room = available(&items);
        ctx.apps = fit_apps(n, slot, least, room);
        if ctx.apps >= n.min(4) && room >= least + if n > 0 { slot } else { 0.0 } {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let priority = |i: &Item<Island>| match i.kind {
            Island::Ai | Island::Memory | Island::Cpu => 0,
            Island::Disk | Island::Tray => 1,
            _ => 2,
        };
        let rank=|kind|priorities.map_or(0,|p|if p.overflow.contains(&kind){2}else if p.compact.contains(&kind){1}else{0});
        let Some(out) = items.iter().filter(|i| !i.kind.fixed() && i.kind != Island::ShowDesktop && grown.is_none_or(|(k,_)|k!=i.kind)).max_by_key(|i| (rank(i.kind),priority(i), far(i))).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
        if st.on(lunet_core::tools::Feature::Collapse){ctx.fit.remove(out);}
        if out == Island::Ai && ctx.codex_shortcut {
            ctx.codex_shortcut = false;
            n = st.tasks_on(ctx.monitor, false).len();
        }
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    // The corner is a separate target, irrespective of persisted order. Measure it
    // with the other buttons, then reserve its space even when a panel expands.
    let corner = items.iter().position(|i| i.kind == Island::ShowDesktop).map(|at| {
        let i = items.remove(at);
        Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w }
    });
    let width = corner.map_or(ctx.w, |c| c.x + MARGIN - gap);
    // Fit the pair as one unit, including when the player grows. Restore
    // both hit surfaces below so Ctrl-drag and Shift-drag stay independent.
    let joined = tray_seam(&items).map(|at| {
        let second = items.remove(at + 1);
        let first = items[at];
        items[at].w += second.w;
        (first, second)
    });
    // Both modes use the same configured sides and the same apps anchor.
    let mut placed = edge_row(&items, ctx.w, gap, width);
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one from the side opens away from the pill.
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        placed = grow(&placed, i, s.0.min((width - 2.0 * MARGIN).max(1.0)), hold, width, GAP, MARGIN);
    }
    if let Some((first, second)) = joined {
        if let Some(at) = placed.iter().position(|p| p.kind == first.kind) {
            placed[at].w = first.w;
            let x = placed[at].x + first.w;
            placed.insert(at + 1, Placed { kind: second.kind, x, w: second.w });
        }
    }
    placed.extend(corner);
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let depth = bar::PILL_H / 2.0 + if wide { 0.0 } else { MARGIN };
    let line = if bottom { ctx.h - depth } else { depth };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ => rest,
        };
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    let mut out: Vec<_> = placed.into_iter().map(place).collect();
    if let Some(drag) = drag {
        let ghost = crate::icon_order::GHOST;
        let (w, h) = bar::size(st, sh, *ctx, ghost);
        if w > 0.0 {
            let x = (drag.cursor - w * 0.5).clamp(0.0, (ctx.w - w).max(0.0));
            out.push((ghost, rect(x, line - h * 0.5, w, h)));
        }
    }
    out
}

/// Keep the whole row clear.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let inset = MARGIN + bar::PILL_H + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}

/// Start and its search page always use the centre of the chosen monitor.
pub fn start(st: &State, ctx: Ctx, size: (f32, f32)) -> Rect {
    popover(st, ctx, rect(ctx.w * 0.5, 0., 0., 0.), size)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunet_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn narrow_screens_use_per_display_priority_without_mutating_order(){
        use lunet_core::{extras::Priorities,tools::Feature,tasks::Task};
        use crate::state::{Toast,To};
        use std::time::{Duration,Instant};
        use Island::*;
        let sh=shared();
        let(mut ctx,mut st)=screen(1536.,864.);
        st.cfg.tools.enable(Feature::Collapse,true);
        st.cfg.bar.order=vec![Cpu,Memory,Pill,Apps,Disk,Status];
        st.cfg.tools.extras.priorities.insert(String::new(),Priorities{compact:vec![Pill,Cpu],overflow:vec![Disk,Memory]});
        st.tasks=(0..14).map(|k|Task{id:format!("demo-{k}"),windows:vec![k+1],pinned:false}).collect();
        let saved=st.cfg.bar.order.clone();
        let mut saw_art=false;
        let mut saw_menu=false;
        for dpi in [1.,1.25,1.5]{
            for continuous in [false,true]{
                st.cfg.bar.continuous=continuous;
                for title in ["Intro","Music with a long title that should make space for the tray"]{
                    st.track=Some(lunet_platform::media::Track{app:"Music".into(),title:title.into(),artist:"Band".into(),cover:None,playing:true,position:12.,duration:55.,at:Instant::now(),can_prev:true,can_next:true,can_seek:true,sources:1});
                    for toast in [false,true]{
                        st.toast=toast.then(||Toast{note:lunet_platform::notify::Note{id:2,app:"Test".into(),aumid:"test".into(),title:"Hello".into(),body:"Message".into(),at:5,fraction:0,reply:None,face:None,link:None},to:To::Sender,until:Instant::now()+Duration::from_secs(5)});
                        for px in [2560.,1536.,1280.,1080.,1280.,1920.,3840.]{
                            ctx.w=px/dpi;
                            let v=islands(&st,&sh,&mut ctx,None);
                            assert!(v.windows(2).all(|p|p[0].1.right()<=p[1].1.x+0.1),"{} {v:?}",ctx.w);
                            assert!(v.iter().all(|(_,r)|r.x>=-0.1&&r.right()<=ctx.w+0.1),"{} {v:?}",ctx.w);
                            assert!([Status,Apps].iter().all(|k|v.iter().any(|i|i.0==*k)));
                            saw_art|=ctx.fit.compact(Pill);
                            saw_menu|=ctx.fit.overflow(Disk);
                            if px==3840.{assert_eq!(ctx.fit,Default::default());}
                        }
                    }
                }
            }
        }
        assert!(saw_art&&saw_menu);
        assert_eq!(st.cfg.bar.order,saved);
        st.cfg.tools.enable(Feature::Collapse,false);
        ctx.w=840.;
        islands(&st,&sh,&mut ctx,None);
        assert_eq!(ctx.fit,Default::default());
    }
    #[test]
    fn status_expands_left_while_media_stays_on_both_edges() {
        use std::time::{Duration, Instant};
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.0, 864.0);
        st.cfg.bar.order = vec![Island::Apps, Island::Pill, Island::Status, Island::ShowDesktop];
        st.track = Some(lunet_platform::media::Track {
            app: "Music".into(), title: "Track".into(), artist: "Artist".into(), cover: None, playing: true,
            position: 0., duration: 200., at: Instant::now(), can_next: true, can_prev: true, can_seek: true, sources: 1,
        });
        let toast = crate::state::Toast {
            note: lunet_platform::notify::Note { fraction: 0, id: 7, app: "App".into(), aumid: String::new(), title: "Hello".into(),
                body: "Message".into(), at: 0, face: None, reply:None, link: None },
            until: Instant::now() + Duration::from_secs(60),
            to: crate::state::To::Sender,
        };
        let find = |row: &[(Island, Rect)], kind| row.iter().find(|(i, _)| *i == kind).unwrap().1;
        for continuous in [true, false] {
            st.cfg.bar.continuous = continuous;
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                for left in [true, false] {
                    st.cfg.bar.move_player(left);
                    st.toast = None;
                    let old = with_peek(&st, &sh, &mut ctx, None, true);
                    st.toast = Some(toast.clone());
                    let row = with_peek(&st, &sh, &mut ctx, None, true);
                    let (before, after) = (find(&old, Island::Status), find(&row, Island::Status));
                    assert!(after.x < before.x && after.w > before.w);
                    assert_eq!((before.right(), before.y, before.h), (after.right(), after.y, after.h));
                    assert_eq!(find(&old, Island::ShowDesktop), find(&row, Island::ShowDesktop));
                    let pill = find(&row, Island::Pill);
                    assert_eq!(pill.h, bar::PILL_H);
                    assert_eq!(pill.w, find(&old, Island::Pill).w);
                    assert_eq!(st.pill(), crate::state::Pill::Media);
                    assert!(row.windows(2).all(|p| p[0].1.right() <= p[1].1.x));
                }
            }
        }
        st.toast = None;
        st.code = Some(crate::state::Code { digits: "123456".into(), from: "App".into(), copied: false, until: toast.until });
        assert!(st.status_code().is_some());
        assert_eq!(st.pill(), crate::state::Pill::Media);
        st.toast = Some(toast);
        assert!(st.status_code().is_none());
        assert!(st.status_toast().is_some());
    }
    #[test]
    fn continuous_fits_live_widgets_and_overflow_on_both_edges() {
        use lunet_core::tasks::Task;
        use lunet_core::usage::{Plan, Window};
        use Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.0, 864.0);
        st.cfg.bar.continuous = true;
        st.cfg.bar.order = vec![Cpu, Memory, Disk, Network, Apps, Ai, Pill, Tray, Status, ShowDesktop];
        st.cfg.ai.detail = lunet_core::config::Detail::Numbers;
        st.accounts = vec![Plan { id: "local".into(), name: "Local".into(), windows: vec![Window { label: "Window".into(), used: 44.0, resets_at: 0, length: 18000 }], ..Default::default() }];
        for edge in [Edge::Top, Edge::Bottom] {
            st.cfg.bar.edge = edge;
            for n in [0, 1, 6, 60] {
                st.tasks = (0..n).map(|k| Task { id: k.to_string(), pinned: true, ..Default::default() }).collect();
                for width in [540.0, 800.0, 1024.0, 1280.0, 1366.0, 1536.0, 1920.0, 2560.0] {
                    ctx.w = width;
                    let v = islands(&st, &sh, &mut ctx, None);
                    let get = |kind| v.iter().find(|p| p.0 == kind).map(|p| p.1);
                    for i in [Apps, Status, Pill] {
                        assert!(get(i).is_some(), "{width} {n} {i:?}");
                    }
                    if width >= 1024.0 {
                        for i in [Cpu, Memory, Ai, Disk, Network] {
                            assert!(get(i).is_some(), "{width} {n} {i:?}");
                        }
                    }
                    assert!(v.windows(2).all(|p| p[0].1.right() <= p[1].1.x), "{width} {n} {v:?}");
                    for (_, r) in &v {
                        assert!(r.x >= 0.0 && r.right() <= width, "{width} {n} {r:?}");
                        assert_eq!(r.cy(), if edge == Edge::Top { bar::PILL_H / 2.0 } else { ctx.h - bar::PILL_H / 2.0 });
                    }
                    if width >= 1280.0 && n <= 6 {
                        assert!((get(Apps).unwrap().cx() - width / 2.0).abs() <= 1.0);
                        assert_eq!(ctx.apps, n);
                    }
                    if n == 60 && width <= 1536.0 {
                        assert!(ctx.apps < n);
                    }
                }
            }
        }
    }
    #[test]
    fn adaptive_bar_keeps_order_and_never_drops_a_task() {
        use lunet_core::tasks::Task;
        use lunet_core::usage::{Plan, Window};
        use Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.0, 864.0);
        st.cfg.bar.continuous = true;
        st.cfg.bar.obsidian = true;
        st.cfg.bar.order = vec![Ai, Cpu, Memory, Disk, Network, Apps, Pill, Tray, Status, ShowDesktop];
        st.cfg.ai.detail = lunet_core::config::Detail::Names;
        st.accounts.push(Plan {
            id: "codex".into(),
            name: "Codex".into(),
            maker: "Codex".into(),
            windows: vec![Window { used: 60.0, resets_at: 0, length: 18000, label: String::new() }],
            ..Default::default()
        });
        let mut seen = Vec::new();
        for width in [480.0, 640.0, 800.0, 1024.0, 1280.0, 1366.0, 1536.0, 1920.0, 2560.0] {
            ctx.w = width;
            for mode in [AppSpacing::Roomy, AppSpacing::Compact, AppSpacing::Auto] {
                st.cfg.bar.app_spacing = mode;
                for count in (0..=45).chain([64, 100, 200]) {
                    st.tasks = (1..=count).map(|i| Task { id: i.to_string(), windows: vec![i as isize], pinned: i <= 5 }).collect();
                    st.active = count as isize;
                    let v = islands(&st, &sh, &mut ctx, None);
                    assert!(v.iter().any(|(i, _)| *i == Apps));
                    assert!(v.iter().all(|(_, r)| r.x >= 0.0 && r.right() <= width), "{width} {count} {mode:?} {v:?}");
                    assert!(v.windows(2).all(|t| t[0].1.right() <= t[1].1.x));
                    assert!(ctx.apps <= count);
                    let tasks = st.bar_tasks(ctx);
                    assert_eq!(tasks.len(), count);
                    if ctx.apps > 0 {
                        assert!(tasks[..ctx.apps].iter().any(|t| t.windows.contains(&st.active)));
                    }
                    assert_eq!(tasks.iter().map(|t| t.id.as_str()).collect::<std::collections::HashSet<_>>().len(), count);
                    if count > 0 {
                        assert_eq!(st.tasks[0].id, "1");
                    }
                    match mode {
                        AppSpacing::Roomy => assert_eq!(ctx.density, Density::Regular),
                        AppSpacing::Compact => assert!(ctx.density.compact()),
                        AppSpacing::Auto if width == 1536.0 && seen.last() != Some(&ctx.density) => seen.push(ctx.density),
                        _ => {}
                    }
                }
            }
        }
        assert_eq!(seen, [Density::Regular, Density::Close, Density::Compact, Density::Minimal]);
    }
    #[test]
    fn floating_and_continuous_keep_the_same_app_spacing_and_player_side() {
        use Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1920., 1080.);
        st.cfg.bar.order = vec![Ai, Apps, Pill, Status, ShowDesktop];
        st.cfg.bar.obsidian = true;
        for continuous in [false, true] {
            st.cfg.bar.continuous = continuous;
            for left in [false, true] {
                st.cfg.bar.move_player(left);
                for spacing in [AppSpacing::Roomy, AppSpacing::Compact] {
                    st.cfg.bar.app_spacing = spacing;
                    let v = islands(&st, &sh, &mut ctx, None);
                    let get = |i| v.iter().find(|p| p.0 == i).unwrap().1;
                    assert_eq!(ctx.density.compact(), spacing == AppSpacing::Compact);
                    assert!((get(Apps).cx() - ctx.w / 2.).abs() <= 1.);
                    assert_eq!(get(Pill).cx() < get(Apps).cx(), left);
                    if left { assert!(get(Ai).right() <= get(Pill).x); }
                    assert!(v.windows(2).all(|p| p[0].1.right() <= p[1].1.x));
                    assert!(!with_peek(&st, &sh, &mut ctx, None, false).iter().any(|p| p.0 == ShowDesktop));
                }
            }
        }
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = lunet_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(lunet_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = start(&st, ctx, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), ctx.w * 0.5);
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn mini_blur_clip_matches_the_reserved_strip_to_the_pixel() {
        let (_, mut st) = screen(1920., 1080.);
        st.cfg.bar.continuous = true;
        st.cfg.general.size = lunet_core::config::Size::Tiny;
        for (dpi, expected) in [(1., 35), (1.25, 43), (1.5, 52), (1.75, 60), (2., 69)] {
            let scale = dpi * st.cfg.general.size.factor();
            assert_eq!(strip_px(&st, scale), expected);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let (top, bottom) = strip_insets(&st, scale, 1080);
                assert_eq!(1080 - top - bottom, expected);
                assert_eq!(if edge == Edge::Bottom { bottom } else { top }, 0);
            }
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        // The anchored right group makes exactly one slot of space. The left
        // group and the centred app buttons remain where they were.
        assert_eq!(after.len(), before.len());
        let mut right_group = false;
        for ((new_kind, new), (kind, old)) in after.iter().zip(&before) {
            assert_eq!(new_kind, kind);
            let dx = if right_group { -(r.w + GAP) } else { 0. };
            assert_eq!(*new, old.offset(dx, 0.));
            right_group |= *kind == Island::Apps;
        }
        st.cfg.bar.order.rotate_right(1);
        st.cfg.bar.order.push(Island::Cpu);
        for wide in [false, true] {
            st.cfg.bar.continuous = wide;
            for w in [300.0, 1500.0] {
                let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
                assert_eq!(v.last().unwrap().0, Island::ShowDesktop);
                assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&v.last().unwrap().1.right()));
                assert!(v.windows(2).all(|p| p[0].1.right() <= p[1].1.x));
            }
        }
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
