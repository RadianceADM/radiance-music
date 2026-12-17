//! Account (the menu, and the sidebar's foot): signing in with Google keeps Liked Songs and playlists on every
//! device (radiance-music #1757). The same sign-in sends ratings. The sync itself is `crate::sync`'s worker; what
//! it brings from the account is applied here, on the window's thread, the way a change made here is.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::*;
use crate::feedback::{self, Account};
use crate::sync::{self, SyncState};
use radiance_core::library_sync::{LikeRow, PlaylistRow};

pub const SIGNED_OUT: &str = "Sign in to keep your Liked Songs and playlists on every device.";

/// What the Account dialog and the sidebar's foot show.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    pub account: Option<(String, String)>,
    pub state: SyncState,
}

/// "Synced just now" / "Synced 2 min ago" / "Synced 3 h ago" / "Synced 2 days ago".
pub fn synced_words(at_ms: i64, now_ms: i64) -> String {
    let s = ((now_ms - at_ms).max(0) / 1000) as u64;
    match s {
        0..=59 => "Synced just now".into(),
        60..=3599 => format!("Synced {} min ago", s / 60),
        3600..=86_399 => format!("Synced {} h ago", s / 3600),
        _ => {
            let d = s / 86_400;
            format!("Synced {d} day{} ago", if d == 1 { "" } else { "s" })
        }
    }
}

/// The line under the name.
pub fn state_words(state: &SyncState, now_ms: i64) -> String {
    match state {
        SyncState::SignedOut => SIGNED_OUT.into(),
        SyncState::Waiting => "Waiting for internet: your changes are kept and sent then.".into(),
        SyncState::Syncing => "Syncing…".into(),
        SyncState::Synced { at_ms } => synced_words(*at_ms, now_ms),
        SyncState::Problem(why) => why.clone(),
    }
}

/// The sidebar's shorter line.
pub fn foot_words(state: &SyncState, now_ms: i64) -> String {
    match state {
        SyncState::Waiting => "Waiting for internet".into(),
        SyncState::Problem(_) => "Not synced: open Account".into(),
        other => state_words(other, now_ms),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// RADIANCE_SHOT_ACCOUNT=signed-out|synced|waiting|problem: what the screenshots show (nothing is sent).
fn shot_shown() -> Option<Shown> {
    let who = Some(("Juan dela Cruz".to_string(), "juan@example.com".to_string()));
    Some(match std::env::var("RADIANCE_SHOT_ACCOUNT").ok()?.as_str() {
        "signed-out" => Shown { account: None, state: SyncState::SignedOut },
        "waiting" => Shown { account: who, state: SyncState::Waiting },
        "problem" => Shown { account: who, state: SyncState::Problem("Your library is bigger than Radiance Music keeps (20 000 liked songs, 500 playlists, 5 000 songs a playlist).".into()) },
        _ => Shown { account: who, state: SyncState::Synced { at_ms: now_ms() - 120_000 } },
    })
}

thread_local! {
    static UI: RefCell<Option<std::rc::Weak<Ui>>> = const { RefCell::new(None) };
    /// Songs unliked on another device while playing here: to the Trash once another song starts.
    static UNSAVE_LATER: RefCell<Vec<Track>> = const { RefCell::new(Vec::new()) };
    static FOOT: RefCell<Option<(gtk::Label, gtk::Label)>> = const { RefCell::new(None) };
    static DIALOG: RefCell<Option<(glib::WeakRef<adw::PreferencesDialog>, adw::PreferencesGroup, Arc<AtomicBool>)>> = const { RefCell::new(None) };
    static LAST: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// The rows the Account dialog shows now (made again when what's shown changes).
    static ROWS: RefCell<Vec<gtk::Widget>> = const { RefCell::new(Vec::new()) };
}

impl Ui {
    /// The sync's worker started (not in a screenshot copy), its results applied on this thread; the sidebar's foot
    /// kept up to date.
    pub(super) fn start_sync(self: &Rc<Self>) {
        UI.with(|u| *u.borrow_mut() = Some(Rc::downgrade(self)));
        if std::env::var_os("RADIANCE_SHOT").is_none() {
            sync::start(Box::new(|likes, lists| {
                let (tx, rx) = std::sync::mpsc::channel();
                glib::MainContext::default().invoke(move || {
                    let ui = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()));
                    let done = ui.map(|ui| ui.apply_remote(likes, lists)).is_some();
                    let _ = tx.send(done);
                });
                rx.recv_timeout(std::time::Duration::from_secs(120)).unwrap_or(false)
            }));
        }
        self.refresh_account();
        glib::timeout_add_seconds_local(3, || {
            if let Some(ui) = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) {
                ui.refresh_account();
            }
            glib::ControlFlow::Continue
        });
    }

    /// What changed on the account, applied as a change made here would be: a song liked elsewhere is saved as
    /// liking it here saves it; one unliked elsewhere goes to the Trash (after it stops playing).
    fn apply_remote(self: &Rc<Self>, likes: Vec<LikeRow>, lists: Vec<PlaylistRow>) {
        let (mut added, mut removed) = (Vec::new(), Vec::new());
        for l in &likes {
            match crate::db::apply_remote_like(l) {
                crate::db::RemoteLike::Added(t) => added.push(t),
                crate::db::RemoteLike::Removed(t) => removed.push(t),
                crate::db::RemoteLike::Same => {}
            }
        }
        let mut lists_changed = false;
        for p in &lists {
            lists_changed |= crate::db::apply_remote_playlist(p);
        }
        if !added.is_empty() || !removed.is_empty() {
            *self.liked.borrow_mut() = crate::db::liked();
            for t in added {
                let missing = t.file.as_ref().is_none_or(|f| !Path::new(f).exists());
                let saves = library::saves(&t) || (t.source == Source::YouTube && crate::servers::any_joined());
                if missing && saves {
                    self.save_liked(t);
                }
            }
            let playing = self.current.borrow().as_ref().map(|t| t.key());
            for gone in removed {
                if playing.as_deref() == Some(gone.key().as_str()) {
                    UNSAVE_LATER.with(|w| w.borrow_mut().push(gone));
                } else {
                    bg(move || library::unsave(&gone), |_| {});
                }
            }
            self.refresh_hearts();
            self.render_liked();
            self.refresh_mix_later();
        }
        if lists_changed {
            self.render_playlist_nav();
            if let Some(id) = self.playlist_now.get() {
                if crate::db::playlists().iter().any(|p| p.0 == id) {
                    self.open_playlist(id);
                } else {
                    self.playlist_now.set(None);
                    self.stack.set_visible_child_name("liked");
                }
            }
        }
    }

    /// Another song started (or none plays): saved copies of songs unliked elsewhere go to the Trash now, unless
    /// liked again meanwhile or still the one playing.
    pub(super) fn unsave_waiting(&self) {
        let playing = self.current.borrow().as_ref().map(|t| t.key());
        let liked: HashSet<String> = self.liked.borrow().iter().map(|t| t.key()).collect();
        let now: Vec<Track> = UNSAVE_LATER.with(|w| {
            let mut w = w.borrow_mut();
            let (now, later): (Vec<Track>, Vec<Track>) = w.drain(..).filter(|t| !liked.contains(&t.key())).partition(|t| playing.as_deref() != Some(t.key().as_str()));
            *w = later;
            now
        });
        if !now.is_empty() {
            bg(move || now.iter().for_each(library::unsave), |_| {});
        }
    }

    /// The sidebar's foot: who's signed in and how syncing is getting on; a click opens Account.
    pub(super) fn account_foot(self: &Rc<Self>) -> gtk::Widget {
        let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build();
        let line = gtk::Label::builder().xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build();
        let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
        words.append(&name);
        words.append(&line);
        let inside = gtk::Box::builder().spacing(10).build();
        inside.append(&gtk::Image::builder().icon_name("avatar-default-symbolic").pixel_size(24).build());
        inside.append(&words);
        let b = gtk::Button::builder().child(&inside).css_classes(["flat", "account-foot"]).tooltip_text("Account").margin_start(6).margin_end(6).margin_bottom(6).build();
        let me = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.account_dialog();
            }
        });
        FOOT.with(|f| *f.borrow_mut() = Some((name, line)));
        b.upcast()
    }

    /// Who's signed in (read off this thread: the keyring may take a moment), then the foot and an open dialog.
    pub(super) fn refresh_account(self: &Rc<Self>) {
        if let Some(s) = shot_shown() {
            return self.show_account(s);
        }
        let me = Rc::downgrade(self);
        bg(
            || Shown { account: feedback::signed_in().map(|a| (a.name, a.email)), state: sync::state() },
            move |mut s| {
                if s.account.is_none() {
                    s.state = SyncState::SignedOut;
                }
                if let Some(me) = me.upgrade() {
                    me.show_account(s);
                }
            },
        );
    }

    fn show_account(self: &Rc<Self>, s: Shown) {
        FOOT.with(|f| {
            if let Some((name, line)) = f.borrow().as_ref() {
                match &s.account {
                    Some((n, e)) => name.set_label(if n.is_empty() { e } else { n }),
                    None => name.set_label("Sign in"),
                }
                line.set_label(&match &s.account {
                    Some(_) => foot_words(&s.state, now_ms()),
                    None => "Keep your lists on every device".into(),
                });
            }
        });
        let changed = LAST.with(|l| l.replace(Some(s.clone())).as_ref() != Some(&s));
        let open = DIALOG.with(|d| d.borrow().as_ref().map(|(w, g, stop)| (w.upgrade().is_some(), g.clone(), stop.clone())));
        if let Some((true, group, stop)) = open {
            // signed in or out: the rows made again; else only its words (the clock moves on)
            if changed || matches!(s.state, SyncState::Synced { .. }) {
                self.fill_account(&group, &s, &stop);
            }
        }
    }

    pub(super) fn account_dialog(self: &Rc<Self>) {
        let dialog = adw::PreferencesDialog::builder().title("Account").content_width(560).content_height(440).build();
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::builder()
            .title("Your Radiance account")
            .description("Your Liked Songs and playlists, the same on every computer and phone you sign in on.")
            .build();
        page.add(&group);
        dialog.add(&page);
        let stop = Arc::new(AtomicBool::new(false));
        DIALOG.with(|d| *d.borrow_mut() = Some((dialog.downgrade(), group.clone(), stop.clone())));
        ROWS.with(|r| r.borrow_mut().clear());
        // drawn with what's known before it opens (it takes its height from its rows then); a check follows
        let known = shot_shown().or_else(|| LAST.with(|l| l.borrow().clone())).unwrap_or(Shown { account: None, state: SyncState::SignedOut });
        self.fill_account(&group, &known, &stop);
        LAST.with(|l| *l.borrow_mut() = Some(known));
        dialog.connect_closed(move |_| {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            DIALOG.with(|d| *d.borrow_mut() = None);
        });
        dialog.present(Some(&self.window));
        self.refresh_account();
    }

    /// The Account dialog's rows for what's shown now.
    fn fill_account(self: &Rc<Self>, group: &adw::PreferencesGroup, s: &Shown, stop: &Arc<AtomicBool>) {
        for row in ROWS.with(|r| r.take()) {
            group.remove(&row);
        }
        let add = |row: &adw::ActionRow| {
            group.add(row);
            ROWS.with(|r| r.borrow_mut().push(row.clone().upcast()));
        };
        match &s.account {
            None => {
                let row = adw::ActionRow::builder().title("Not signed in").subtitle(SIGNED_OUT).build();
                row.add_prefix(&gtk::Image::from_icon_name("avatar-default-symbolic"));
                add(&row);
                let me = Rc::downgrade(self);
                let stop = stop.clone();
                let sign_in = icon_button("web-browser-symbolic", "Sign in with Google", true, move |b| {
                    if let Some(me) = me.upgrade() {
                        me.account_sign_in(b, stop.clone());
                    }
                });
                let row = adw::ActionRow::builder().title("Opens your browser").subtitle("Your ratings use this sign-in too.").build();
                row.add_suffix(&sign_in);
                add(&row);
            }
            Some((name, email)) => {
                let row = adw::ActionRow::builder().title(if name.is_empty() { email.as_str() } else { name.as_str() }).subtitle(email.as_str()).build();
                row.add_prefix(&gtk::Image::from_icon_name("avatar-default-symbolic"));
                add(&row);
                let state = adw::ActionRow::builder().title("Liked Songs and playlists").subtitle(state_words(&s.state, now_ms())).build();
                if matches!(s.state, SyncState::Problem(_)) {
                    state.add_prefix(&gtk::Image::builder().icon_name("dialog-warning-symbolic").css_classes(["warning"]).build());
                }
                let now = icon_button("view-refresh-symbolic", "Sync Now", false, |_| sync::sync_now());
                now.set_sensitive(s.state != SyncState::Syncing);
                state.add_suffix(&now);
                add(&state);
                let me = Rc::downgrade(self);
                let out = icon_button("system-log-out-symbolic", "Sign Out", false, move |_| {
                    let Some(me) = me.upgrade() else { return };
                    let weak = Rc::downgrade(&me);
                    bg(
                        || {
                            if let Some(a) = feedback::signed_in() {
                                feedback::sign_out_there(&a.token);
                            }
                            feedback::forget();
                        },
                        move |_| {
                            if let Some(me) = weak.upgrade() {
                                me.toast("Signed out. Your lists stay on this computer.");
                                me.refresh_account();
                            }
                        },
                    );
                });
                let row = adw::ActionRow::builder().title("Sign out of this computer").subtitle("Your Liked Songs and playlists stay here as they are; they just stop syncing.").build();
                row.add_suffix(&out);
                add(&row);
            }
        }
    }

    /// Google in the browser (as Rate's sign-in), then a sync at once.
    fn account_sign_in(self: &Rc<Self>, button: &gtk::Button, stop: Arc<AtomicBool>) {
        button.set_sensitive(false);
        let b = button.downgrade();
        let me = Rc::downgrade(self);
        bg(
            move || {
                feedback::sign_in(&stop, &|url: &str| {
                    let url = url.to_string();
                    glib::MainContext::default().invoke(move || {
                        gtk::UriLauncher::new(&url).launch(None::<&gtk::Window>, gio::Cancellable::NONE, |_| {});
                    });
                })
            },
            move |got: Result<Account, feedback::Failure>| {
                if let Some(b) = b.upgrade() {
                    b.set_sensitive(true);
                }
                let Some(me) = me.upgrade() else { return };
                match got {
                    Ok(_) => {
                        sync::sync_now();
                        me.toast("Signed in. Your Liked Songs and playlists will sync.");
                    }
                    Err(f) => me.toast(&f.words()),
                }
                me.refresh_account();
            },
        );
    }

    /// Account open (screenshots, with RADIANCE_SHOT_ACCOUNT for its state).
    pub fn shot_account(self: &Rc<Self>) {
        self.account_dialog();
    }
}

/// A button with its icon and words (owner: every button carries an icon).
fn icon_button(icon: &str, label: &str, main: bool, on: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name(icon).label(label).build()).valign(gtk::Align::Center).build();
    if main {
        b.add_css_class("suggested-action");
    }
    b.connect_clicked(on);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_words_read_naturally() {
        let now = 10_000_000_000;
        assert_eq!(synced_words(now - 5_000, now), "Synced just now");
        assert_eq!(synced_words(now - 120_000, now), "Synced 2 min ago");
        assert_eq!(synced_words(now - 3 * 3_600_000, now), "Synced 3 h ago");
        assert_eq!(synced_words(now - 86_400_000, now), "Synced 1 day ago");
        assert_eq!(synced_words(now - 2 * 86_400_000, now), "Synced 2 days ago");
        assert_eq!(synced_words(now + 5_000, now), "Synced just now"); // a clock a little ahead
    }

    #[test]
    fn each_state_has_its_words() {
        assert_eq!(state_words(&SyncState::SignedOut, 0), SIGNED_OUT);
        assert!(state_words(&SyncState::Waiting, 0).starts_with("Waiting for internet"));
        assert_eq!(state_words(&SyncState::Problem("Too big.".into()), 0), "Too big.");
        assert_eq!(foot_words(&SyncState::Waiting, 0), "Waiting for internet");
        assert_eq!(foot_words(&SyncState::Problem("Too big.".into()), 0), "Not synced: open Account");
    }
}
