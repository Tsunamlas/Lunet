//! Doing what was asked for.
use crate::app::{App, Tick};
use crate::jobs;
use crate::overlay::{grows_from, panel_owner, Slot};
use crate::state::*;
use crate::surface::Poke;
use crate::views::topic;
use lunet_core::edit::TextBox;
use lunet_core::i18n::tr;
use lunet_core::removal::Remove;
use lunet_core::stash::StashKind;
use lunet_core::store::{OwnEvent, Todo};
use lunet_core::{quickadd, Rect};
use lunet_platform::{apps, audio, clipboard, media, net, notify, power, taskbar, tray, util, wallpaper, wins};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

// Use Phone Link's own per-device routes. Never launch a URI from text or a
// notification preview, and never reuse another phone's application arguments.
impl PhoneSection {
    fn action(self, card: &serde_json::Value) -> Option<&str> {
        let route = match self {
            Self::Messages => "ms-phone:messages",
            Self::Calls => "ms-phone:calling",
            Self::Photos => "ms-phone:photos",
            Self::Files => "ms-phone:filetransfer",
            Self::Apps => "ms-phone:remoting",
        };
        if let Some(url) = card.get("selectAction").and_then(|v| v.get("url")).and_then(|s| s.as_str()) {
            if url.len() <= 2048 && !url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"')
                && url.split('?').next() == Some(route)
                && (self != Self::Apps || (url.contains("deviceid=") && (!url.contains("packagename=") || url.contains("packagename=yourphone.phonescreen")))) {
                return Some(url);
            }
        }
        match card {
            serde_json::Value::Array(a) => a.iter().find_map(|v|self.action(v)),
            serde_json::Value::Object(o) => ["body","items","columns"].iter().filter_map(|key|o.get(*key)).find_map(|v|self.action(v)),
            _ => None,
        }
    }
    fn link(self) -> Option<String> {
        let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join(r"Packages\Microsoft.YourPhone_8wekyb3d8bbwe\LocalState\StartMenu\StartMenuCompanion.json");
        if std::fs::metadata(&path).ok()?.len() > 4_194_304 { return None; }
        let data = std::fs::read(path).ok()?;
        let card = serde_json::from_slice(data.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&data)).ok()?;
        self.action(&card).map(str::to_owned)
    }
}

#[test]
fn phone_routes_only_open_matching_card_actions() {
    let card = serde_json::json!({"body":[
        {"selectAction":{"url":"ms-phone:remoting?cid=other"}},
        {"selectAction":{"url":"https://example.org/ms-phone:photos"}},
        {"items":[{"columns":[{"selectAction":{"url":"ms-phone:messages?startScenarioId=demo"}}]}]},
        {"selectAction":{"url":"ms-phone:remoting?deviceid=demo"}}
    ]});
    assert_eq!(PhoneSection::Messages.action(&card),Some("ms-phone:messages?startScenarioId=demo"));
    assert_eq!(PhoneSection::Photos.action(&card),None);
    assert_eq!(PhoneSection::Apps.action(&card),Some("ms-phone:remoting?deviceid=demo"));
}

/// Where an action was started.
#[derive(Clone, Copy)]
pub struct At {
    pub monitor: isize,
    pub slot: Slot,
    pub from: Rect,
    pub x: f32,
    pub y: f32,
}

pub struct TrayClick {
    at: At,
    when: Instant,
    owner: (isize,u32,u32,String),
    pub profile: bool,
}
impl TrayClick {
    fn same_icon(&self, icon: &tray::Icon) -> bool {
        self.owner.0 == icon.hwnd && self.owner.1 == icon.uid && self.owner.3 == icon.pin_key
            && self.owner.2 == tray::owner_pid(icon)
    }
    pub fn accepts(&self, icon: &tray::Icon, monitor: isize, slot: Slot) -> bool {
        self.at.monitor == monitor && self.at.slot == slot && self.same_icon(icon)
    }
}

fn near_click(a: At, b: At, scale:f32, radius:(i32,i32)) -> bool {
    a.monitor == b.monitor && a.slot == b.slot && ((a.x-b.x)*scale).round().abs() <= radius.0 as f32
        && ((a.y-b.y)*scale).round().abs() <= radius.1 as f32
}

#[test]
fn profile_clicks_must_share_monitor_surface_and_pixel_tolerance() {
    let a = At { monitor:1, slot:Slot::Bar(lunet_core::config::Island::Tray), from:lunet_core::rect(0.,0.,32.,32.), x:10., y:10. };
    assert!(near_click(a,At{x:11., ..a},2.,(2,2)));
    for b in [At{x:12., ..a},At{y:12., ..a},At{monitor:2,..a},At{slot:Slot::Pop,..a}] {
        assert!(!near_click(a,b,2.,(2,2)));
    }
}

impl App {
    pub fn set_favorite(&mut self,item:crate::views::start::Favorite,pos:Option<usize>) {
        use crate::views::start::{Favorite,placed,save_favorites};
        let app=matches!(item,Favorite::App(_));
        let items=placed(&self.st,item,pos);
        self.set(|c| save_favorites(c,&items,app));
        self.dirty |= topic::VIEW;
    }
    pub fn show_desktop(&mut self) {
        self.close(false);
        if !taskbar::toggle_desktop() {
            self.say(tr("Show desktop"), tr("That did not work"));
        }
    }
    pub fn act(&mut self, a: Act, at: At) {
        if matches!(a,Act::NightLight) {
            self.st.night_light=lunet_platform::power::toggle_night_light();
            self.dirty|=topic::VIEW | topic::POWER;
            if self.st.night_light.is_none(){self.say(tr("Night light"),tr("That did not work"));}
            return;
        }
        // Keep the parent at its original screen position while switching columns.
        if at.slot == Slot::Menu {
            if let Act::Open(What::Menu(target @ (Menu::Bar | Menu::Widgets | Menu::Modes))) = &a {
                if let Some(screen) = self.screen(at.monitor) {
                    if let Some(s) = screen.surface(Slot::Menu) {
                        let ctx = screen.ctx;
                        let parent = crate::views::menu::column_size(&self.st,&self.gfx.shared,ctx,&Menu::Bar);
                        let size = crate::views::menu::size(&self.st,&self.gfx.shared,ctx,target);
                        let x = s.rect.x + if self.st.submenu_left { (s.rect.w-parent.0).max(0.0) } else { 0.0 };
                        let y = if self.st.cfg.bar.edge == lunet_core::config::Edge::Bottom { (s.rect.bottom()-size.1).max(crate::layout::MARGIN) } else { s.rect.y };
                        let left = size.0 > parent.0 && x+size.0 > ctx.w-crate::layout::MARGIN;
                        self.st.submenu_left = left;
                        self.open_menu(What::Menu(target.clone()),at.monitor,if left {x+parent.0-size.0} else {x},y);
                        return;
                    }
                }
            }
        }
        // Keep the background editor open while applying changes.
        let preview = matches!(a, Act::Set(_))
            && matches!(self.shown.menu.as_ref().map(|p| &p.what), Some(What::Menu(Menu::SettingsBackdrop(_))));
        if at.slot == Slot::Menu && !preview && !matches!(a, Act::NoticeSound(_)) {
            self.close_menu();
        }
        match a {
            Act::None | Act::Slide(_) => {}
            Act::Tool(a)=>self.tool_action(a,at),
            Act::TransferSettings(task) => self.transfer_settings(task),
            Act::ImportBackground => crate::translucent::choose(self.link.clone()),
            Act::ExportBackground => self.export_background(),
            Act::PreviewBackground => self.preview_background(),
            Act::UndoBackground => self.undo_background(),
            Act::Open(What::Menu(m)) => {
                // A menu of the bar has nothing to do with the panel that is open next to it.
                if matches!(at.slot, Slot::Bar(i) if self.panel().is_some_and(|p| grows_from(&self.st, p) != Some(i))) {
                    self.close(false);
                }
                self.open_menu(What::Menu(m), at.monitor, at.x, at.y)
            }
            // It must not take the keyboard from whatever the screenshot is for.
            Act::Open(What::Shot) => self.open_soft(What::Shot, at.monitor, at.from),
            Act::Open(w) => {
                let from = matches!(w, What::Windows(_)).then_some(at.from);
                self.open(w, Some(at.monitor), from)
            }
            Act::Toggle(What::Deck(crate::views::deck::Deck::Shelf)) => {
                if self.shown.shelf.is_some(){self.hide_shelf();}
                else{self.close(false);self.show_shelf(at.monitor,Some(at.from));}
            }
            Act::Toggle(w) => {
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    let from = (self.st.cfg.bar.floating_panels && panel_owner(&w).is_some() || matches!(w, What::Deck(_) | What::Widget(lunet_core::config::Island::Apps))).then_some(at.from);
                    self.open(w, Some(at.monitor), from)
                }
            }
            Act::Close => self.close(true),
            Act::CloseMenu => self.close_menu(),
            Act::FindSetting(page, y, title) => {
                self.open(What::Settings(page), Some(at.monitor), None);
                self.st.settings_scroll = (y - 40.0).max(0.0);
                self.st.setting_hit = Some((y, title));
            }
            Act::ClearSettingsQuery => {
                self.show_focus(None);
                self.set_field(Some(Field::SettingsQuery));
                self.st.drafts.insert(Field::SettingsQuery, TextBox::default());
                self.edited(Field::SettingsQuery);
            }
            Act::CloseSettings => {
                self.st.drafts.remove(&Field::SettingsQuery);
                self.st.setting_hit = None;
                self.close(true);
                self.st.minimized_settings=None;
                self.st.settings_scroll=0.;
                self.dirty|=topic::APPS;
            }

            Act::App(id) => self.app(&id, at),
            Act::Windows(id) => self.open(What::Windows(id), Some(at.monitor), Some(at.from)),
            Act::Launch(id) => self.launch(id, false),
            Act::Phone(section) => {
                if let Some(link) = section.link() {
                    self.act(Act::Url(link), at);
                } else {
                    self.launch("Microsoft.YourPhone_8wekyb3d8bbwe!App".into(), false);
                }
            }
            Act::Admin(id) => self.launch(id, true),
            Act::NewWindow(id) => self.launch(id, false),
            Act::Pin(id) => {
                let mut v = self.st.pins().to_vec();
                if !v.contains(&id) {
                    v.push(id);
                }
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::Unpin(id) => {
                let mut v = self.st.pins().to_vec();
                v.retain(|p| *p != id);
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::StartPin(id,on) => self.set_favorite(crate::views::start::Favorite::App(id),on.then_some(usize::MAX)),
            Act::FavoriteSlot(_) | Act::UnfavoriteDrop => {}
            Act::Uninstall(id) => {
                self.expect();
                self.close(false);
                if let Some(a) = self.st.app(&id).cloned() {
                    if matches!(a.remove, Remove::Package(_)) {
                        self.say(&tr("Uninstalling {}").replace("{}", &a.name), "");
                    }
                    jobs::uninstall(&self.link, a);
                }
            }
            Act::HideApp(id) => self.set(|c| c.bar.hidden_apps.push(id)),
            Act::CodexColor(hex) => {
                if self.st.field == Some(Field::CodexColor) {
                    self.st.field = None;
                }
                self.st.drafts.insert(Field::CodexColor, TextBox::new(&hex));
                self.set(|c| c.ai.codex_color = hex);
                self.dirty |= topic::EDIT;
            }
            Act::ChooseSpaceApp => {
                let link = self.link.clone();
                let parent = self.settings_owner();
                util::picker_thread("space-app", move || {
                    if let Some(path) = crate::pick::space_app(parent) { link.send(jobs::Msg::SpaceApp(path)); }
                });
            }
            Act::ChooseIcon(id) => {
                self.close(false);
                jobs::choose_icon(&self.link, id);
            }
            Act::ResetIcon(id) => self.set(|c| {
                c.bar.icons.remove(&id);
            }),
            Act::CloseApp(id) => {
                for h in self.windows_of(&id, at.monitor) {
                    wins::close(h);
                }
            }
            Act::EndTask(id) => {
                let windows = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd) == Some(&id));
                if !wins::end_window_tasks(windows) {
                    self.say(tr("Windows did not allow it"), &self.st.app_name(&id));
                }
            }
            Act::EndProcess(pid) => {
                if !wins::end_task(pid) {
                    self.say(tr("Windows did not allow it"), "");
                }
            }
            Act::Window(h) => {
                self.close(false);
                wins::activate(h);
            }
            Act::ShowDesktop => self.show_desktop(),
            Act::SwitchPage(index) => self.switch_to_index(index),
            Act::CloseWindow(h) => {
                wins::close(h);
                self.st.wins.retain(|x| x.hwnd != h);
                // Use the same selection repair as windows closed outside the switcher.
                self.st.owner.remove(&h);
                self.sync_switcher();
                self.dirty |= topic::ALL;
                self.after(Tick::Windows, 200);
            }

            Act::Media(mut c) => {
                if let media::Cmd::Jump(delta) = c {
                    if let Some(t) = self.st.track.as_mut().filter(|t| t.can_seek && t.duration > 0.0) {
                        let target = (t.now() + f64::from(delta)).clamp(0.0,t.duration);
                        (t.position,t.at) = (target,Instant::now());
                        c = media::Cmd::Seek(target);
                        self.dirty |= topic::MEDIA;
                    }
                }
                if c == media::Cmd::Toggle {
                    // Do not wait for the player to answer.
                    if let Some(t) = &mut self.st.track {
                        (t.position, t.at, t.playing) = (t.now(), Instant::now(), !t.playing);
                        self.dirty |= topic::MEDIA;
                    }
                }
                let _ = self.to.media.send(c);
            }
            Act::Timer(s) => self.timer(s, false),
            Act::Focus => self.timer(self.st.cfg.home.focus_minutes * 60, true),
            Act::TimerPause => {
                if let Some(t) = &mut self.st.timer {
                    match t.paused.take() {
                        Some(left) => t.ends = Instant::now() + left,
                        None => t.paused = Some(t.left()),
                    }
                }
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }
            Act::TimerStop => {
                self.st.timer = None;
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }

            Act::StartSystem(section,page) => {
                self.st.start_system = section;
                self.st.disk_page = page;
                self.st.top.clear();
                self.later(Tick::Stats, 0);
                self.dirty |= topic::VIEW;
            }
            Act::MoveTile(from,to) => {
                if let Some(order) = crate::views::start::reordered(&self.st,from,to) {
                    self.set(|c| c.search.folder_order = order);
                    self.dirty |= topic::VIEW;
                }
            }
            Act::RemoveTile(i) => {
                if crate::views::start::visible_folders(&self.st).contains(&i) {
                    self.set(|c| c.search.removed_folders.push(i));
                    self.dirty |= topic::VIEW;
                }
            }
            Act::RestoreTile => {
                self.set(|c| { c.search.removed_folders.pop(); });
                self.dirty |= topic::VIEW;
            }
            Act::EditFolder(i) => {
                self.show_focus(None);
                if i < crate::views::start::folder_count(&self.st) {
                    if self.st.start_folder != Some(i) {
                        self.st.folder_page = 0;
                        self.st.from_favorites = false;
                    }
                    self.st.start_folder = Some(i);
                } else {
                    self.st.start_folder = None;
                }
                let mut draft = TextBox::new(crate::views::start::folder_name(&self.st,i));
                draft.select_all();
                self.st.editing_folder = Some(i);
                self.st.drafts.insert(Field::FolderName,draft);
                self.set_field(Some(Field::FolderName));
                self.dirty |= topic::VIEW;
            }
            Act::CancelFolder => {
                self.st.editing_folder = None;
                self.set_field(self.st.start_folder.is_none().then_some(Field::Search));
                self.dirty |= topic::VIEW;
            }
            Act::StartAll(all) => {
                self.st.editing_folder = None;
                self.st.start_all = all;
                self.st.start_folder = None;
                self.set_field(Some(Field::Search));
                self.dirty |= topic::VIEW;
            }
            Act::FolderPage(page) => {
                self.st.folder_page = page;
                self.dirty |= topic::VIEW;
            }
            Act::ToggleRecent => {
                self.st.recent_expanded ^= true;
                self.dirty |= topic::VIEW;
            }
            Act::FavoriteFolder(i) => {
                let add = !self.st.cfg.search.favorite_folders.contains(&i);
                self.set_favorite(crate::views::start::Favorite::Folder(i),add.then_some(usize::MAX));
            }
            Act::OpenFavorite(i) => {
                self.act(Act::StartFolder(i),at);
                self.st.from_favorites = true;
            }
            Act::StartFolder(i) => {
                self.st.from_favorites = false;
                self.st.start_all = false;
                self.st.start_folder = Some(i);
                self.st.folder_page = 0;
                self.st.editing_folder = None;
                self.set_field(None);
                self.dirty |= topic::VIEW;
            }
            Act::Tab(t) => {
                self.set_field(None);
                self.st.tab = t;
                self.dirty |= topic::VIEW;
            }
            Act::ToggleShots(id) => self.toggle_shots(id),
            Act::ShotStack(id) => {
                if let Some(k) = self.stack_payload(id) {
                    if self.put(&k) {
                        self.close(true);
                        self.say(tr("Screenshot group copied"), tr("Ctrl+V puts it where you want it"));
                    }
                }
            }
            Act::AddFiles => {
                self.close(true);
                let link = self.link.clone();
                util::picker_thread("pick-files", move || {
                    if let Some(files) = crate::pick::files() {
                        link.send(crate::jobs::Msg::PickedFiles(files));
                    }
                });
            }
            Act::Paste(id) => self.paste(id),
            Act::StashCopy(id) => self.copy_item(id),
            Act::Sort(s) => self.sort_clips(s),
            Act::Edit(p) => self.draw_on(p),
            Act::StashPin(id) => {
                if let Some(i) = self.st.stash.items.iter_mut().find(|i| i.id == id) {
                    i.pinned ^= true;
                }
                self.forget_pictures(vec![]);
            }
            Act::StashDelete(id) => {
                let gone = self.st.stash.remove(id);
                self.forget_pictures(gone);
            }
            Act::StashClear => {
                let gone = self.st.stash.clear();
                self.forget_pictures(gone);
            }
            Act::TodoDone(i) => {
                if let Some(t) = self.st.todos.get_mut(i) {
                    t.done ^= true;
                }
                self.todos_changed();
            }
            Act::TodoDelete(i) => {
                if i < self.st.todos.len() {
                    self.st.todos.remove(i);
                }
                self.todos_changed();
            }
            Act::Agent(id) => {
                if self.st.toast.as_ref().is_some_and(|t| t.to == To::Thread(id.clone())) {
                    self.st.toast = None;
                    self.dirty |= topic::NOTES;
                }
                if let Some(link) = lunet_platform::agents::root().and_then(|r| lunet_platform::agents::link(&r, &id)) {
                    self.act(Act::Url(link), at);
                }
            }
            Act::NoteOpen(id, time) => {
                let Some(note) = self.st.notes.iter().chain(self.st.toast.iter().map(|t| &t.note))
                    .find(|n| n.id == id && n.at == time).cloned() else { return; };
                if self.st.toast.as_ref().is_some_and(|t| t.note == note) {
                    self.st.toast = None;
                    self.st.toast_pause = None;
                }
                self.waiting_toasts.retain(|t| t.note != note);
                self.dirty |= topic::NOTES;
                self.close(false);
                let link = self.link.clone();
                util::thread("notification-open", move || {
                    let sent = notify::invoke(&note);
                    link.send(jobs::Msg::NoteResult(Box::new(note), sent));
                });
            }
            Act::NoticeSound(sound) => {
                if self.st.cfg.alerts.sound != sound {
                    self.set(|c| c.alerts.sound = sound);
                }
                audio::notice_sound(sound);
            }
            Act::ToggleWindowsBanners => {
                let hide = !self.st.windows_banners_hidden;
                let (_, failed) = if hide { notify::suppress_banners() } else { notify::restore_banners() };
                self.st.windows_banners_hidden = notify::banners_suppressed();
                if hide && self.st.windows_banners_hidden {
                    self.set(|c| {
                        c.alerts.move_to_lunet = false;
                        c.home.notifications = true;
                        c.alerts.in_pill = true;
                    });
                }
                self.dirty |= topic::VIEW;
                if failed > 0 {
                    self.say(tr("Windows banners"), &tr("Sources that could not be changed: {}").replace("{}", &failed.to_string()));
                } else if hide && !self.st.windows_banners_hidden {
                    self.say(tr("Windows banners"), tr("No banner sources available"));
                }
            }
            Act::NoteDismiss(id) => self.dismiss(id),
            Act::NotesClear => {
                self.to.notes(notify::Cmd::Clear);
                self.waiting_toasts.clear();
                self.st.notes.clear();
                self.prune_digest();
                self.st.toast = None;
                self.dirty |= topic::NOTES;
            }
            Act::CopyCode => {
                if let Some(c) = self.st.code.clone() {
                    if self.copy(&c.digits) {
                        self.st.code = Some(Code { copied: true, until: Instant::now() + Duration::from_millis(1800), ..c });
                        self.dirty |= topic::PILL;
                    }
                }
            }

            Act::Day(d) => {
                self.st.day = d;
                self.dirty |= topic::VIEW;
            }
            Act::Month => {
                self.calendar_wheel = 0;
                self.st.month ^= true;
                self.dirty |= topic::VIEW;
            }
            Act::EventDelete(i) => {
                if i < self.st.own.len() {
                    self.st.own.remove(i);
                }
                self.events_changed();
            }
            Act::Field(f) => self.set_field(Some(f)),
            Act::Submit(f) => self.submit(f),
            Act::Result(i) => {
                if let Some(h) = self.st.results.get(i).cloned() {
                    self.act(h.act, at);
                }
            }

            Act::Session(s) => {
                self.close(false);
                self.save();
                match s {
                    Session::Lock => util::session::lock(),
                    Session::Sleep => util::session::sleep(),
                    Session::SignOut => util::session::sign_out(),
                    Session::Restart => util::session::restart(),
                    Session::ShutDown => util::session::shut_down(),
                }
            }

            Act::Wifi(on) => {
                self.st.net.wifi = Some(on);
                let _ = self.to.net.send(net::Cmd::WifiPower(on));
                if on {
                    self.after(Tick::Rescan, 0);
                }
                self.dirty |= topic::NET;
            }
            Act::WifiAuto(name,on)=>{let _=self.to.net.send(net::Cmd::Auto(name,on));}
            Act::RefreshWifi => self.after(Tick::Rescan, 0),
            Act::Bluetooth(on) => {
                self.st.net.bluetooth = Some(on);
                let _ = self.to.net.send(net::Cmd::BluetoothPower(on));
                self.dirty |= topic::NET;
            }
            Act::Connect(ssid, ask) => {
                if ask {
                    self.st.drafts.insert(Field::WifiPassword, TextBox::default());
                    self.st.wifi_ask = Some(ssid);
                    self.set_field(Some(Field::WifiPassword));
                    self.dirty |= topic::VIEW;
                } else {
                    self.st.wifi_ask = None;
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, None));
                }
            }
            Act::Disconnect => {
                let _ = self.to.net.send(net::Cmd::Disconnect);
            }
            Act::Output(id) => {
                self.st.sound.device.clone_from(&id);
                let _ = self.to.audio.send(audio::Cmd::Device(id));
                self.dirty |= topic::SOUND;
            }
            Act::BrightnessPreset(m, index, asus) => {
                if asus {
                    if self.st.armoury.is_some_and(|a| a.monitor == m && a.switchable(index)) {
                        let _ = self.to.light.send(power::Cmd::Mode(index));
                    }
                } else if let Some(&value) = self.st.cfg.bar.brightness_presets.get(index) {
                    self.slide_to(&Slide::Brightness(m), value as f32 / 100.0);
                }
            }
            Act::Mixer => {
                self.st.mixer ^= true;
                let _ = self.to.audio.send(audio::Cmd::Watch(self.st.mixer));
                self.dirty |= topic::SOUND;
            }
            Act::Mute => {
                self.st.sound.muted ^= true;
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.dirty |= topic::SOUND;
            }
            Act::MuteApp(exe, on) => {
                for s in self.st.sound.sessions.iter_mut().filter(|s| s.exe == exe) {
                    s.muted = on;
                }
                let _ = self.to.audio.send(audio::Cmd::SessionMute(exe, on));
                self.dirty |= topic::SOUND;
            }
            Act::Mode(m) => {
                self.st.mode = Some(m);
                let _ = self.to.power.send(power::Pick::Mode(m));
                self.dirty |= topic::POWER;
            }
            Act::ToggleSaver(id) => {
                if let (Some(b), Some(s)) = (self.st.battery, self.st.saver.filter(|s| s.plan == id)) {
                    let key = format!("{id:032x}");
                    let previous = self.st.cfg.bar.saver_restore.get(&key).copied();
                    let value = s.toggled(b, previous);
                    if value == 100 && s.threshold != 100 && previous != Some(s.threshold) {
                        self.set(|c| { c.bar.saver_restore.insert(key, s.threshold); });
                    }
                    let _ = self.to.power.send(power::Pick::Saver(id, power::Saving::Threshold(value)));
                }
            }
            Act::Saver(id, value) => {
                if self.st.battery.is_some() && self.st.saver.is_some_and(|s| s.plan == id) {
                    let _ = self.to.power.send(power::Pick::Saver(id, value));
                }
            }
            Act::Plan(id) => {
                self.st.saver = None;
                self.st.mode = None;
                self.st.plans.iter_mut().for_each(|p| p.active = p.id == id);
                let _ = self.to.power.send(power::Pick::Plan(id));
                self.dirty |= topic::POWER;
            }

            Act::TrayGroup(id) => {
                self.st.tray_group=(!id.is_empty()).then_some(id);
                self.dirty |= topic::VIEW;
            }
            Act::Tray(i) => {
                let Some(icon) = self.st.tray.get(i) else {return};
                let profile = tray::profile_icon(icon);
                let interval = tray::double_click_time();
                let again = self.tray_click.take().is_some_and(|last| {
                    last.profile == profile && last.when.elapsed() <= interval && last.accepts(icon,at.monitor,at.slot)
                        && self.screen(at.monitor).is_some_and(|s| near_click(last.at,at,s.scale,tray::double_click_radius()))
                });
                if again && profile {
                    self.cancel(Tick::TrayClick);
                    if !self.run.hands_off && !tray::cycle_profiles(&self.st.tray[i]) {
                        self.say(tr("Brightness profiles"), tr("No other mode is available. Check Armoury Crate and skipped profiles."));
                    }
                    return;
                } else if !again {
                    self.tray_click = Some(TrayClick {at, when:Instant::now(), profile,
                        owner:(icon.hwnd, icon.uid, tray::owner_pid(icon), icon.pin_key.clone())});
                    self.later(Tick::TrayClick, interval.as_millis() as u64);
                    // Opening the helper's menu on click one would intercept click two.
                    if profile {return;}
                }
                self.tray_icon(i, at, if again { tray::Click::Double } else { tray::Click::Left });
            }
            Act::TrayMenu(i) => self.tray_icon(i, at, tray::Click::Right),

            Act::Wallpaper(p) => util::thread("set wallpaper", move || {
                wallpaper::set(&p);
            }),
            Act::RefreshLimits => {
                self.limit_reader.check_now();
                self.refresh_spend(true);
            }
            Act::LimitDetails(id) => {
                self.st.expanded_limit = (self.st.expanded_limit.as_ref() != Some(&id)).then_some(id);
                self.dirty |= topic::LIMITS | topic::VIEW;
            }
            Act::ScreenDay(d) => {
                self.st.screen_day = d.clamp(-59, 0);
                self.dirty |= topic::VIEW | topic::SCREEN;
            }
            Act::SwitchLayout => {
                lunet_platform::keys::switch_layout();
                self.layout_hint();
            }
            Act::NightLight => unreachable!(),
            Act::Url(u) => {
                self.expect();
                self.close(false);
                let shot = u.starts_with("ms-screenclip:");
                util::thread("open", move || {
                    if shot {
                        // Our own panel should not be in the picture.
                        std::thread::sleep(Duration::from_millis(350));
                    }
                    if u.eq_ignore_ascii_case("taskmgr.exe") {
                        util::open_task_manager();
                    } else {
                        util::open(&u);
                    }
                });
            }
            Act::Reveal(p) => {
                self.expect();
                self.close(false);
                util::thread("open", move || util::reveal(&p));
            }
            Act::Copy(t) => {
                if self.copy(&t) {
                    self.close(true);
                    self.say(tr("Copied"), &t);
                }
            }
            Act::Town(t) => {
                self.st.drafts.insert(Field::Town, TextBox::default());
                self.set_field(None);
                self.set(|c| c.weather.town = Some(t));
            }
            Act::Set(f) => self.set(|c| f(c)),
            Act::Autostart(mode) => self.startup_mode(Some(mode)),
            Act::Claude(to) => {
                let done = if to == Claude::Code { crate::install::claude_setup() } else { crate::install::claude_undo() };
                match &done {
                    Ok(()) if to == Claude::Code => self.say("Claude Code", tr("Connected. The limits appear after its next answer.")),
                    Ok(()) => {}
                    Err(e) => self.say(tr("That did not work"), e),
                }
                if done.is_ok() || to == Claude::Off {
                    self.set(|c| c.ai.claude = to != Claude::Off);
                }
                self.after(Tick::Limits, 0);
                self.st.claude_ready = crate::install::claude_ready();
                self.dirty |= topic::VIEW | topic::LIMITS;
            }
            Act::LookForUpdate => self.look_for_update(),
            Act::Update => {
                if let (Some(r), false) = (self.st.update.newer().cloned(), self.st.update.busy()) {
                    self.st.update.stage = Stage::Fetching(0.0);
                    self.dirty |= topic::UPDATE;
                    crate::update::fetch(&self.link, r, self.run.trial);
                }
            }
            Act::ColorPicker => {
                self.close(false);
                crate::pick::colour(&self.link);
            }
            Act::Quit => self.quit(),
            Act::RestartExplorer => util::thread("explorer", || {
                let mut pids: Vec<u32> = taskbar::explorer_bars().into_iter().map(wins::pid).collect();
                pids.dedup();
                for p in pids {
                    wins::end(p);
                }
                // Windows usually starts it again by itself.
                std::thread::sleep(Duration::from_secs(3));
                if taskbar::explorer_bars().is_empty() {
                    util::run("explorer.exe", "", false);
                }
            }),
        }
    }

    fn windows_of(&self, id: &str, monitor: isize) -> Vec<isize> {
        self.st.windows_on(id, monitor).iter().map(|w| w.hwnd).collect()
    }
    /// A click on an app: start it, bring it forward, put it away, or go to its next window.
    fn app(&mut self, id: &str, at: At) {
        let monitor = at.monitor;
        let w = self.windows_of(id, monitor);
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| self.st.wins.iter().any(|x| x.hwnd == w[i] && x.minimized));
        let Some(first) = w.first().copied() else {
            return self.launch(id.to_string(), false);
        };
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 => {
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(_) => {
                self.close(false);
                self.poke(id, Poke::Raise);
                // The one at the very back comes next, so clicking again goes through all of them.
                wins::activate(*w.last().unwrap());
            }
            None => {
                self.close(false);
                self.poke(id, Poke::Raise);
                // The window manager owns the entire restore. Never stretch a
                // second copy of the window over the desktop before activating it.
                wins::activate(first);
            }
        }
    }
    /// A click on something an app said: bring it forward. Unlike a click on its icon, this never puts it away.
    pub(crate) fn show(&mut self, id: &str) {
        // On whatever screen it is.
        let all: Vec<isize> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd).is_some_and(|o| o == id)).map(|w| w.hwnd).collect();
        let Some(w) = lunet_core::tasks::to_show(&all, self.st.active) else {
            return self.launch(id.to_string(), false);
        };
        self.close(false);
        self.poke(id, Poke::Raise);
        wins::activate(w);
    }
    fn launch(&mut self, id: String, admin: bool) {
        self.expect();
        self.close(false);
        self.starts(&id);
        util::thread("launch", move || {
            apps::launch(&id, admin);
        });
    }
    fn timer(&mut self, secs: i64, focus: bool) {
        self.st.timer = Some(Timer { total: secs, ends: Instant::now() + Duration::from_secs(secs.max(1) as u64), paused: None, focus });
        self.cancel(Tick::Second);
        self.dirty |= topic::TIMER;
        if self.panel() == Some(&What::Start) {
            self.close(true);
        }
    }
    pub(crate) fn dismiss(&mut self, id: u32) {
        if id != 0 {
            self.waiting_toasts.retain(|t| t.note.id != id);
            self.to.notes(notify::Cmd::Remove(id));
            self.st.notes.retain(|n| n.id != id);
            self.prune_digest();
        }
        if self.st.toast.as_ref().is_some_and(|t| t.note.id == id) {
            self.st.toast = None;
        }
        self.dirty |= topic::NOTES;
    }
    pub fn finish_tray_click(&mut self) {
        let Some(last) = self.tray_click.take().filter(|p| p.profile) else { return; };
        if self.shown.menu.is_some() || self.run.hands_off { return; }
        let Some(i) = self.st.tray.iter().position(|icon| last.same_icon(icon) && tray::profile_icon(icon)) else {return};
        if !self.screen(last.at.monitor).and_then(|s|s.surface(last.at.slot))
            .is_some_and(|s| s.page.out.spots.iter().any(|p| matches!(p.act, Act::Tray(k) if k==i))) {return;}
        self.tray_icon(i,last.at,tray::Click::Right);
    }

    pub fn tray_icon(&mut self, i: usize, at: At, c: tray::Click) {
        // An already-running Steam client can keep its Explorer icon through
        // an update without re-sending the native callback. Only an explicit
        // click may bring that client forward. Ignore the second click.
        if let Some(path) = self.st.tray.get(i).and_then(tray::steam_fallback) {
            match c {
                tray::Click::Left => self.show(&path),
                tray::Click::Right => self.open_menu(What::Menu(Menu::App(path)), at.monitor, at.x, at.y),
                _ => {}
            }
            return;
        }
        // Keyboard users can have their pointer on an entirely different monitor.
        if let (Some(t), Some(screen)) = (self.st.tray.get(i).cloned(), self.screen(at.monitor)) {
            let point = |x: f32, y: f32| (screen.m.x + (x * screen.scale).round() as i32, screen.m.y + (y * screen.scale).round() as i32);
            let (x, y) = point(at.x, at.y);
            let ((left, top), (right, bottom)) = (point(at.from.x, at.from.y), point(at.from.right(), at.from.bottom()));
            // Some programs open their menu with the left button too.
            if !matches!(c,tray::Click::Wheel(_)) && (c == tray::Click::Right || self.shown.panel.is_none()) {
                self.begin_tray_menu(screen.input, t.hwnd, tray::owner_pid(&t));
            }
            tray::click(&t, c, x, y, RECT { left, top, right, bottom });
        }
    }
    pub fn copy(&self, t: &str) -> bool {
        // Automatic checks leave the user's clipboard alone.
        if self.run.hands_off {
            return true;
        }
        clipboard::write(self.link_host(), &clipboard::Clip::Text(t.into()))
    }
    fn todos_changed(&mut self) {
        self.unsaved.todos = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::LISTS;
    }
    fn events_changed(&mut self) {
        self.unsaved.own = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::AGENDA;
    }

    /// Enter in a field, or the button next to it.
    pub fn submit(&mut self, f: Field) {
        let text = self.st.draft(f).trim().to_string();
        let clear = |a: &mut App| {
            a.st.drafts.insert(f, TextBox::default());
            a.dirty |= topic::EDIT;
        };
        match f {
            Field::FolderName => {
                let Some(i) = self.st.editing_folder else { return };
                if text.is_empty() || text.chars().count() > 48 || text.contains(['\n','\r']) {
                    self.say(tr("Folder name"), tr("Enter 1 to 48 characters on one line"));
                    return;
                }
                if crate::views::start::visible_folders(&self.st).into_iter().any(|j| i != j && crate::views::start::folder_name(&self.st,j).to_lowercase() == text.to_lowercase()) {
                    self.say(tr("Folder already exists"), tr("Choose another name"));
                    return;
                }
                self.set(|cfg| {
                    let names = &mut cfg.search.folder_names;
                    if names.len() <= i { names.resize(i+1,String::new()); }
                    names[i] = text;
                });
                self.st.editing_folder = None;
                self.set_field(self.st.start_folder.is_none().then_some(Field::Search));
                self.dirty |= topic::VIEW;
            }
            Field::SettingsQuery => {
                if let Some((n,slot)) = self.front() {
                    let first = self.screens[n].spot(slot,crate::surface::Place::Body(0))
                        .map(|(s,_)|s.act.clone()).filter(|a|matches!(a,Act::FindSetting(..)));
                    if let Some(a) = first { self.act(a,self.keyboard()); }
                }
            }
            Field::Search | Field::Filter | Field::Clips => {}
            Field::Todo | Field::Agenda => {
                let today = self.st.today();
                // On another day's page a day has to be named only to mean a different one.
                let page = if f == Field::Agenda { self.st.day } else { today };
                let Some(e) = quickadd::parse(&text, today, page) else { return };
                let day = e.day;
                match (f, e.minutes) {
                    (Field::Todo, None) => {
                        self.st.todos.push(Todo { text: e.title, done: false, day });
                        self.todos_changed();
                    }
                    (_, m) => {
                        self.st.own.push(OwnEvent { title: e.title, start: day.at(m.unwrap_or(0)) });
                        self.events_changed();
                        if f == Field::Todo {
                            self.st.day = day;
                        }
                    }
                }
                clear(self);
            }
            Field::Timer => {
                if let Some(s) = quickadd::duration(&text) {
                    clear(self);
                    self.set_field(None);
                    self.timer(s, false);
                }
            }
            Field::WifiPassword => {
                if let Some(ssid) = self.st.wifi_ask.take() {
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, Some(self.st.draft(f).to_string())));
                }
                clear(self);
                self.set_field(None);
                self.dirty |= topic::VIEW;
            }
            Field::Town => {
                if let Some(t) = self.st.towns.first().cloned() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| c.weather.town = Some(t));
                }
            }
            Field::Calendar => {
                let url = text.replacen("webcal://", "https://", 1);
                if url.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if url.starts_with("https://") {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.feeds.calendars.contains(&url) {
                            c.feeds.calendars.push(url)
                        }
                    });
                }
            }
            Field::Limits => {
                // Explorer copies paths in quotes.
                let from = text.trim().trim_matches('"').to_string();
                if from.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if from.starts_with("https://") || std::path::Path::new(&from).is_file() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.ai.sources.contains(&from) {
                            c.ai.sources.push(from)
                        }
                    });
                } else if !from.is_empty() {
                    self.say(tr("There is no such file"), &from);
                }
            }
            Field::Group(i) => self.tool_action(crate::tools::Action::Rename(i), self.keyboard()),
            Field::Workspace => self.tool_action(crate::tools::Action::Capture, self.keyboard()),
            Field::WordFrom => self.set_field(Some(Field::WordTo)),
            Field::MixName | Field::WordTo | Field::Daily(_) => {
                use crate::extras::{act, Command};
                let command = match f {
                    Field::MixName => Command::SaveMix,
                    Field::Daily(i) => Command::Budget(i),
                    _ => Command::SaveWord,
                };
                self.set_field(None);
                self.act(act(command), self.keyboard());
            }
            Field::Reply | Field::ToolName | Field::Name | Field::Font | Field::Github | Field::CodexColor => self.set_field(None),
        }
    }
    /// Fields that hold a setting take effect when they are left.
    pub fn commit_field(&mut self) {
        let Some(f) = self.st.field else { return };
        let t = self.st.draft(f).trim().to_string();
        match f {
            Field::Name => self.set(|c| c.general.name = t),
            Field::Font => self.set(|c| c.look.font = t),
            Field::CodexColor => {
                if let Some(color) = lunet_core::color::Color::parse(&t) {
                    self.set(|c| c.ai.codex_color = color.hex());
                } else {
                    self.say(tr("Invalid colour"), tr("Enter six hex digits, for example #00CC88"));
                }
                self.st.drafts.insert(f, TextBox::new(&self.st.cfg.ai.codex_color));
            }
            Field::Github => {
                // A pasted address of the profile is fine too.
                let name = t.trim_end_matches('/').rsplit(['/', '@']).next().unwrap_or("").to_string();
                self.set(|c| c.feeds.github = name)
            }
            _ => {}
        }
    }

    /// The colour under the pointer, and the click that takes it.
    pub fn picked(&mut self, p: Option<(lunet_core::color::Color, i32, i32, bool)>) {
        self.shown.picker = None;
        self.dirty |= topic::VIEW;
        let Some((c, x, y, taken)) = p else { return };
        let hex = c.hex();
        if taken {
            self.copy(&hex);
            self.keep(StashKind::Text(hex.clone()));
            self.say(tr("Copied"), &hex);
        } else {
            self.cursor_tip(hex, x, y);
        }
    }

    /// To-dos ticked off before today have done their duty.
    pub fn tidy(&mut self) {
        let today = self.st.today();
        self.st.todos.retain(|t| !(t.done && t.day < today));
        let old = self.st.now - 90 * 86400;
        self.st.own.retain(|e| e.start > old);
    }
}
