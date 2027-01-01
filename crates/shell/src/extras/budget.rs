//! A local comparison with CodeBurn estimates, unrelated to the provider's quota.
use super::{App, State, F};
use crate::jobs::Provider;
use lunet_core::{i18n::tr, store};

fn cents(text: &str) -> Option<u32> {
    let text = text.trim();
    let (whole, fraction) = text.split_once([',', '.']).unwrap_or((text, ""));
    if fraction.len() > 2 || whole.is_empty() && fraction.is_empty() || !whole.bytes().chain(fraction.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let units = if whole.is_empty() { 0 } else { whole.parse::<u32>().ok()? };
    let cents = if fraction.is_empty() { 0 } else { fraction.parse::<u32>().ok()? * if fraction.len() == 1 { 10 } else { 1 } };
    units.checked_mul(100)?.checked_add(cents).filter(|v| *v <= 100_000_000)
}
/// Only the local day and highest threshold, never amounts, account IDs or conversations.
#[derive(Default)]
pub struct Notice {
    day: i64,
    level: [u8; 2],
}
impl Notice {
    fn cross(&mut self, today: i64, i: usize, limit: u32, usd: f64) -> Option<u8> {
        if limit == 0 || !usd.is_finite() || usd < 0. || today < self.day {
            return None;
        }
        if self.day != today {
            self.day = today;
            self.level = [0; 2];
        }
        let level = [100u8, 80].into_iter().find(|n| usd * 10_000. + 1e-7 >= f64::from(limit) * f64::from(*n))?;
        if self.level[i] >= level {
            return None;
        }
        self.level[i] = level;
        Some(level)
    }
}
impl Provider {
    pub fn slot(self) -> usize {
        match self {
            Self::Codex => 0,
            Self::Claude => 1,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }
}
impl State {
    pub fn budget(&self, p: Provider) -> u32 {
        if !self.on(F::Budgets) || self.private_mode() {
            return 0;
        }
        self.cfg.tools.extras.budgets[p.slot()]
    }
}
impl App {
    pub(super) fn save_budget(&mut self, i: usize) {
        use crate::state::Field;
        if i > 1 || self.st.private_mode() {
            return;
        }
        let Some(n) = cents(self.st.draft(Field::Daily(i))) else {
            self.say(tr("Daily cost alerts"), tr("Enter an amount in USD with up to two decimal places."));
            return;
        };
        self.set(|c| c.tools.extras.budgets[i] = n);
        self.st.drafts.remove(&Field::Daily(i));
        if n > 0 {
            self.refresh_budgets(true)
        }
    }
    pub fn refresh_budgets(&mut self, force: bool) {
        if !self.st.on(F::Budgets) || self.st.private_mode() || self.st.cfg.tools.extras.budgets == [0; 2] {
            return;
        }
        let mut providers = crate::views::widgets::spend_providers(&self.st);
        providers.retain(|(p, _)| self.st.budget(*p) > 0);
        if providers.is_empty() {
            return;
        }
        for &(p, _) in &providers {
            self.st.lifetime.cache(p).budget_pending = true;
        }
        if force {
            self.st.lifetime.refresh(&self.link, &providers, &self.st.cfg.ai.currency, true);
        } else {
            self.pending_budgets();
        }
    }
    // Coalesce a burst into one final scan per active provider. Once caught
    // up, nothing wakes in the background until the next usage event.
    pub fn pending_budgets(&mut self) {
        use crate::app::Tick;
        self.cancel(Tick::Budget);
        let mut ready = Vec::new();
        let eligible = crate::views::widgets::spend_providers(&self.st);
        for p in [Provider::Codex, Provider::Claude] {
            let allowed = self.st.budget(p) > 0 && eligible.iter().any(|a| a.0 == p);
            let c = self.st.lifetime.cache(p);
            if !allowed {
                c.budget_pending = false;
                continue;
            }
            if !c.budget_pending || c.loading {
                continue;
            }
            let wait = c.budget_wait();
            if wait.is_zero() {
                ready.push((p, true));
            } else {
                self.after(Tick::Budget, wait.as_millis() as u64 + 1);
            }
        }
        if !ready.is_empty() {
            self.st.lifetime.refresh(&self.link, &ready, &self.st.cfg.ai.currency, false);
        }
    }
    pub fn budget_notice(&mut self, p: Provider) {
        let limit = self.st.budget(p);
        if limit == 0 {
            return;
        }
        let sample = self.st.lifetime.data(p);
        let Some((date, cost, _)) = sample.recent.filter(|v| v.0 == self.st.today() && !sample.failed) else { return };
        if !crate::views::widgets::spend_providers(&self.st).iter().any(|x| x.0 == p) {
            return;
        }
        let path = lunet_platform::util::data_dir().join("budget-alerts.json");
        let history = self.st.extra.more.notice.get_or_insert_with(|| {
            let (day, level) = store::load(&path);
            Notice { day, level }
        });
        if let Some(n) = history.cross(date.days(), p.slot(), limit, cost) {
            let saved = store::save(&path, &(history.day, history.level)).is_ok();
            let name = if saved { p.label() } else { tr("Lunet could not save your data. Check free space and try the update again.") };
            self.say(tr("Daily cost alerts"), &format!("{} · CodeBurn · {n}%", name));
        }
    }
}
#[test]
fn day_and_provider_are_independent_across_restart() {
    let mut h = Notice::default();
    assert_eq!(h.cross(100, 0, 1000, 7.99), None);
    assert_eq!(h.cross(100, 0, 1000, 8.), Some(80));
    let (day, level) = serde_json::from_str(&serde_json::to_string(&(h.day, h.level)).unwrap()).unwrap();
    let mut h = Notice { day, level };
    assert_eq!(h.cross(100, 0, 1000, 8.5), None);
    assert_eq!(h.cross(100, 1, 1000, 12.), Some(100));
    assert_eq!(h.cross(100, 0, 1000, 10.), Some(100));
    assert_eq!(h.cross(100, 0, 1000, 8.), None);
    assert_eq!(h.cross(101, 0, 1000, 8.), Some(80));
    assert_eq!(h.cross(100, 0, 1000, 13.), None);
}
#[test]
fn currency_thresholds_are_integer_cents() {
    for (t, n) in [("1,2", 120), ("10.01", 1001), (".5", 50), ("0", 0)] {
        assert_eq!(cents(t), Some(n));
    }
    for t in ["", "-1", "1.234", "0.9.9", "1000001", "1e2", "NaN"] {
        assert_eq!(cents(t), None);
    }
}
