//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use crate::state::*;
use crate::ui::*;
use lunet_core::i18n::tr;
use lunet_core::rect;

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;
const NAV: f32 = 36.0;
const MIN_TILE: f32 = 170.0;

/// Keep the tiles legible and avoid registering a live DWM thumbnail for every
/// open window on a busy desktop. The final page uses the same frame and grid.
#[derive(Clone, Copy)]
pub(crate) struct Page {
    pub first: usize,
    pub end: usize,
    pub capacity: usize,
    cols: usize,
    w: f32,
    h: f32,
}

pub(crate) fn page(n: usize, selected: usize, mut ctx: Ctx) -> Page {
    let cols = ((ctx.w * 0.86 - 2.0 * PAD) / MIN_TILE).floor().clamp(1.0, 9.0) as usize;
    let rows = ((ctx.h * 0.74 - 2.0 * PAD - NAV) / (MIN_TILE / 1.6 + HEAD)).floor().max(1.0) as usize;
    let capacity = (rows * cols).min(24);
    let first = selected.min(n.saturating_sub(1)) / capacity * capacity;
    if n > capacity {
        ctx.h -= NAV / 0.74;
    }
    let (cols, w, h) = grid(n.min(capacity), ctx);
    Page { first, end: (first + capacity).min(n), capacity, cols, w, h }
}

/// Columns and tile size for `n` windows on this screen.
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    let n = n.max(1);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD);
    let tile = |cols: usize| (room.0 / cols as f32).min(330.0).min((room.1 / n.div_ceil(cols) as f32 - HEAD) * 1.6);
    // As big as possible while everything fits. Several ways to do that: rather wide than tall, and full rows.
    let most = (1..=n.min(9)).map(tile).fold(0.0, f32::max);
    let shape = |cols: usize| {
        let rows = n.div_ceil(cols);
        let wide = cols as f32 * most / (rows as f32 * (most / 1.6 + HEAD));
        (wide / 2.2).ln().abs() + 0.3 * (cols * rows - n) as f32
    };
    let cols = (1..=n.min(9)).filter(|c| tile(*c) > most - 0.5).min_by(|a, b| shape(*a).total_cmp(&shape(*b))).unwrap_or(1);
    (cols, most, most / 1.6 + HEAD)
}

/// Column and row of the `i`th of `n` windows. A last row that is not full stands in the middle.
fn cell(i: usize, n: usize, cols: usize) -> (f32, f32) {
    let row = i / cols;
    let free = cols - (n - row * cols).min(cols);
    ((i % cols) as f32 + free as f32 / 2.0, row as f32)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.switch.len();
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    if n == 0 {
        return (380.0, 130.0 + filter);
    }
    let Page { cols, w, h, capacity, .. } = page(n, st.selected, ctx);
    let nav = if n > capacity { NAV } else { 0.0 };
    ((cols as f32 * w + 2.0 * PAD).max(260.0), n.min(capacity).div_ceil(cols) as f32 * h + 2.0 * PAD + filter + nav)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if !st.draft(Field::Filter).is_empty() {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    if st.switch.is_empty() {
        return ui.empty(a, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    }
    let total = st.switch.len();
    let Page { first, end, capacity, cols, w, h } = page(total, st.selected, ui.ctx);
    if total > capacity {
        let mut nav = a.cut_bottom(NAV).center(176.0, 30.0);
        let prev = nav.cut_left(30.0);
        let next = nav.cut_right(30.0);
        if first > 0 {
            ui.icon_button(prev, g::LEFT, tr("Previous page"), Act::SwitchPage(first - capacity));
        }
        if end < total {
            ui.icon_button(next, g::RIGHT, tr("Next page"), Act::SwitchPage(end));
        }
        ui.center(&format!("{} / {}", first / capacity + 1, total.div_ceil(capacity)), nav, 12., 600, c.dim);
    }
    let left = a.cx() - cols as f32 * w / 2.0;
    for (i, hwnd) in st.switch[first..end].iter().enumerate() {
        let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
        let id = st.owner.get(hwnd).cloned().unwrap_or_default();
        let (x, y) = cell(i, end - first, cols);
        let r = rect(left + x * w, a.y + y * h, w, h).inset(4.0, 4.0);
        let on = i + first == st.selected;
        if on {
            ui.out.ring = Some((r, 16.0));
        }
        let s = ui.spot(r, &st.window_caption(win), 16.0, Act::Window(*hwnd));
        s.role = Role::Radio(on);
        s.glow = None;
        let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
        ui.picture(&IconRef::App(id.clone()), t.cut_left(18.0).center(17.0, 17.0));
        t.cut_left(7.0);
        let close = t.cut_right(26.0).center(24.0, 24.0);
        ui.icon_button(close, g::CLOSE, &format!("{} {}", tr("Close"), st.window_caption(win)), Act::CloseWindow(*hwnd));
        if i < 9 && st.draft(Field::Filter).is_empty() {
            ui.center(&(i + 1).to_string(), t.cut_right(18.0), 11.0, 600, c.faint);
        }
        ui.text(&st.window_caption(win), t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
        ui.p.fill(shot, 11.0, c.card);
        if st.private_mode()||win.minimized {
            // The window manager keeps the last picture of it, which covers this. One that was never open has none.
            ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
        }
        if !st.private_mode(){ui.out.thumbs.push((*hwnd, shot));}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn large_desktops_page_without_shrinking_tiles_or_jumping_on_the_last_page() {
        for (w, h) in [(640., 480.), (1280., 720.), (1920., 1080.), (3840., 2160.)] {
            let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 0, w, h };
            let front = page(121, 0, ctx);
            for i in 0..121 {
                let p = page(121, i, ctx);
                assert!((p.first..p.end).contains(&i));
                assert!(p.end <= 121 && p.end - p.first <= 24);
                assert!(p.w >= MIN_TILE - 0.5);
                assert_eq!((front.w, front.h, front.cols), (p.w, p.h, p.cols));
                assert!(p.capacity.div_ceil(p.cols) as f32 * p.h + 2.0 * PAD + NAV + 40. <= h);
            }
        }
    }

    #[test]
    fn minimized_windows_have_a_picture_too() {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        let look = lunet_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for (hwnd, minimized) in [(1, false), (2, true)] {
            st.wins.push(lunet_platform::wins::Win { hwnd, title: "Files".into(), aumid: String::new(), exe: String::new(), pid: 1, minimized, monitor: 0 });
            st.switch.push(hwnd);
        }
        let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let (w, h) = size(&st, ctx);
        let mut shown = vec![];
        let gfx = lunet_compose::Gfx::new().unwrap();
        gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
            p.inner(rect(0.0, 0.0, w, h), |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                let actions = &ui.out.spots;
                for (i, h) in [1, 2].into_iter().enumerate() {
                    let close = actions.iter().find(|s| matches!(s.act, Act::CloseWindow(w) if w == h)).unwrap();
                    let hit = actions.iter().rev().find(|s| s.r.contains(close.r.cx(), close.r.cy())).unwrap();
                    assert!(matches!(hit.act, Act::CloseWindow(w) if w == h));
                    assert!(close.r.y + close.r.h <= ui.out.thumbs[i].1.y);
                }
                shown = ui.out.thumbs.iter().map(|t| t.0).collect();
            })
        })
        .unwrap();
        assert_eq!(shown, [1, 2]);

        for hwnd in 3..=57 {
            st.wins.push(lunet_platform::wins::Win { hwnd, ..st.wins[0].clone() });
            st.switch.push(hwnd);
        }
        st.selected = 56;
        let page = page(st.switch.len(), st.selected, ctx);
        let (w, h) = size(&st, ctx);
        gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
            let mut ui = Ui::new(p, &st, ctx);
            draw(&mut ui);
            let visible = ui.out.thumbs.iter().map(|t| t.0).collect::<Vec<_>>();
            assert_eq!(visible, st.switch[page.first..]);
            let nav = ui.out.spots.iter().find(|s| matches!(s.act, Act::SwitchPage(_))).unwrap();
            assert!(matches!(nav.act, Act::SwitchPage(to) if to == page.first - page.capacity));
            assert!(ui.out.thumbs.iter().all(|(_, r)| r.bottom() <= nav.r.y));
            let tile = ui.out.spots.iter().find(|s| matches!(s.act, Act::Window(57))).unwrap();
            assert_eq!(ui.out.ring.unwrap().0, tile.r);
        }).unwrap();
    }

    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 0, monitor: 0, w, h };
            for n in 1..60 {
                let (cols, tw, th) = grid(n, ctx);
                assert!(cols as f32 * tw + 2.0 * PAD <= w && n.div_ceil(cols) as f32 * th + 2.0 * PAD <= h * 0.8, "{n} on {w}x{h}");
                assert!(tw > 40.0, "{n} on {w}x{h}: {tw}");
            }
        }
    }

    #[test]
    fn a_short_last_row_stands_in_the_middle() {
        let cells = |n, cols| (0..n).map(|i| cell(i, n, cols)).collect::<Vec<_>>();
        assert_eq!(cells(5, 3), [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.5, 1.0), (1.5, 1.0)]);
        assert_eq!(cells(4, 2), [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
        assert_eq!(cells(1, 1), [(0.0, 0.0)]);
    }

    #[test]
    fn wide_rather_than_tall() {
        let ctx = Ctx { fit:Default::default(), codex_shortcut: false, density: Default::default(), apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let cols = |n| grid(n, ctx).0;
        assert_eq!((cols(1), cols(2), cols(3), cols(4)), (1, 2, 3, 2));
        assert_eq!((cols(5), cols(6), cols(7), cols(8), cols(9)), (3, 3, 4, 4, 3));
    }
}
