//! Account (the menu, and the sidebar's foot): signing in with Google keeps Liked Songs and playlists on every
//! device (radiance-music #1757). The same sign-in sends ratings. The sync itself is `crate::sync`'s worker; what
//! it brings from the account is applied here, on the window's thread, the way a change made here is.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::*;
use crate::feedback::{self, Account};
use crate::sync::{self, foot_words, line_words, Decision, Held, SyncState, ENDED, SIGNED_OUT};
use radiance_core::library_sync::{LikeRow, PlaylistRow};

/// What the Account dialog and the sidebar's foot show.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    pub account: Option<(String, String)>,
    pub state: SyncState,
    /// When the lists last matched the account's.
    pub last: Option<i64>,
    /// The browser's sign-in is on its way.
    pub signing: bool,
    /// Why the last sign-in didn't go.
    pub error: Option<String>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// RADIANCE_SHOT_ACCOUNT=signed-out|signing|error|off|synced|waiting|problem|held: what the screenshots show
/// (nothing is sent).
fn shot_shown() -> Option<Shown> {
    let who = Some(("Juan dela Cruz".to_string(), "juan@example.com".to_string()));
    let last = Some(now_ms() - 2 * 3_600_000);
    let of = |account: Option<(String, String)>, state| Shown { account, state, last, signing: false, error: None };
    Some(match std::env::var("RADIANCE_SHOT_ACCOUNT").ok()?.as_str() {
        "signed-out" => of(None, SyncState::SignedOut),
        "signing" => Shown { signing: true, ..of(None, SyncState::SignedOut) },
        "error" => Shown { error: Some(feedback::Failure::Offline.sign_in_words()), ..of(None, SyncState::SignedOut) },
        "off" => of(who, SyncState::Off),
        "waiting" => of(who, SyncState::Waiting),
        "problem" => of(who, SyncState::Problem("Your library is bigger than your account keeps.".into())),
        "held" => of(who, SyncState::Held(Held { songs: 42, lists: 1, cut: 0, set: 0 })),
        _ => of(who, SyncState::Synced { at_ms: now_ms() - 120_000 }),
    })
}

thread_local! {
    static UI: RefCell<Option<std::rc::Weak<Ui>>> = const { RefCell::new(None) };
    /// Songs unliked on another device while playing here: to the Trash once another song starts.
    static UNSAVE_LATER: RefCell<Vec<Track>> = const { RefCell::new(Vec::new()) };
    static FOOT: RefCell<Option<(gtk::Label, gtk::Label)>> = const { RefCell::new(None) };
    static DIALOG: RefCell<Option<(glib::WeakRef<adw::PreferencesDialog>, adw::PreferencesGroup, Arc<AtomicBool>)>> = const { RefCell::new(None) };
    static LAST: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// The browser's sign-in on its way (its Cancel), and why the last one didn't go.
    static SIGNING: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    static ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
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
                    let done = ui.is_some_and(|ui| ui.apply_remote(likes, lists));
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
    fn apply_remote(self: &Rc<Self>, likes: Vec<LikeRow>, lists: Vec<PlaylistRow>) -> bool {
        let (mut added, mut removed) = (Vec::new(), Vec::new());
        let mut kept_all = true;
        for l in &likes {
            match crate::db::apply_remote_like(l) {
                Some(crate::db::RemoteLike::Added(t)) => added.push(t),
                Some(crate::db::RemoteLike::Removed(t)) => removed.push(t),
                Some(crate::db::RemoteLike::Same) => {}
                None => kept_all = false,
            }
        }
        let mut lists_changed = false;
        for p in &lists {
            match crate::db::apply_remote_playlist(p) {
                Some(changed) => lists_changed |= changed,
                None => kept_all = false,
            }
        }
        if !added.is_empty() || !removed.is_empty() {
            let Some(liked) = crate::db::liked_read() else { return false };
            *self.liked.borrow_mut() = liked;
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
        kept_all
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
            || {
                let account = feedback::signed_in().map(|a| (a.name, a.email));
                let mut state = sync::state();
                match &account {
                    None if state != SyncState::Ended => state = SyncState::SignedOut,
                    Some(_) if !feedback::sync_on() => state = SyncState::Off,
                    // just turned on, before the first round
                    Some(_) if matches!(state, SyncState::Off | SyncState::SignedOut | SyncState::Ended) => state = SyncState::Syncing,
                    _ => {}
                }
                Shown { account, state, last: sync::last_synced(), signing: false, error: None }
            },
            move |mut s| {
                s.signing = SIGNING.with(|x| x.borrow().is_some());
                s.error = ERROR.with(|x| x.borrow().clone());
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
                    None if s.state == SyncState::Ended => "Signed out: sign in again".into(),
                    None => "Keep your lists on every device".into(),
                });
            }
        });
        let changed = LAST.with(|l| l.replace(Some(s.clone())).as_ref() != Some(&s));
        let open = DIALOG.with(|d| d.borrow().as_ref().map(|(w, g, stop)| (w.upgrade().is_some(), g.clone(), stop.clone())));
        if let Some((true, group, stop)) = open {
            // made again only when what's shown changed, so a button being pressed isn't taken away
            if changed {
                self.fill_account(&group, &s, &stop);
            }
        }
    }

    pub(super) fn account_dialog(self: &Rc<Self>) {
        let dialog = adw::PreferencesDialog::builder().title("Account").content_width(560).content_height(500).build();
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
        ERROR.with(|x| x.borrow_mut().take());
        // drawn with what's known before it opens (it takes its height from its rows then); a check follows
        let known = shot_shown().or_else(|| LAST.with(|l| l.borrow().clone())).unwrap_or(Shown { account: None, state: SyncState::SignedOut, last: None, signing: false, error: None });
        self.fill_account(&group, &known, &stop);
        LAST.with(|l| *l.borrow_mut() = Some(known));
        dialog.connect_closed(move |_| {
            // closed while signing in: cancelled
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
        let add = |title: &str, subtitle: &str| {
            let row = adw::ActionRow::builder().title(title).subtitle(subtitle).use_markup(false).build();
            group.add(&row);
            ROWS.with(|r| r.borrow_mut().push(row.clone().upcast()));
            row
        };
        let warning = || gtk::Image::builder().icon_name("dialog-warning-symbolic").css_classes(["warning"]).build();
        match &s.account {
            None => {
                add("Not signed in", if s.state == SyncState::Ended { ENDED } else { SIGNED_OUT }).add_prefix(&gtk::Image::from_icon_name("avatar-default-symbolic"));
                if let Some(why) = &s.error {
                    add("Sign-in didn't finish", why).add_prefix(&warning());
                }
                if s.signing {
                    let row = add("Finish signing in with Google in your browser", "This window updates by itself.");
                    row.add_prefix(&gtk::Spinner::builder().spinning(true).build());
                    row.add_suffix(&icon_button("process-stop-symbolic", "Cancel", false, |_| {
                        SIGNING.with(|x| {
                            if let Some(stop) = x.borrow().as_ref() {
                                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        });
                    }));
                } else {
                    let me = Rc::downgrade(self);
                    let stop = stop.clone();
                    let sign_in = icon_button("web-browser-symbolic", "Sign in with Google", true, move |_| {
                        if let Some(me) = me.upgrade() {
                            me.account_sign_in(stop.clone());
                        }
                    });
                    add("Opens your browser", "Your ratings use this sign-in too.").add_suffix(&sign_in);
                }
            }
            Some((name, email)) => {
                add(if name.is_empty() { email } else { name }, email).add_prefix(&gtk::Image::from_icon_name("avatar-default-symbolic"));
                let line = line_words(&s.state, s.last, now_ms());
                match s.state {
                    SyncState::Off => {
                        let me = Rc::downgrade(self);
                        let on = icon_button("view-refresh-symbolic", "Turn On Sync", true, move |_| {
                            sync::turn_on();
                            if let Some(me) = me.upgrade() {
                                me.refresh_account();
                            }
                        });
                        add("Liked Songs and playlists", &line).add_suffix(&on);
                    }
                    SyncState::Held(shown) => {
                        // the set drawn here goes back with the answer, so it counts only for what was read
                        let set = shown.set;
                        add("Removed on another device", &line).add_prefix(&warning());
                        add("Keep them", "They stay here and go back to your account.").add_suffix(&icon_button("emblem-favorite-symbolic", "Keep Them", true, move |_| sync::decide(Decision::Keep, set)));
                        add("Remove them", "Their saved files go to the Trash.").add_suffix(&icon_button("user-trash-symbolic", "Remove Here Too", false, move |_| sync::decide(Decision::Remove, set)));
                    }
                    _ => {
                        let row = add("Liked Songs and playlists", &line);
                        if matches!(s.state, SyncState::Problem(_)) {
                            row.add_prefix(&warning());
                        }
                        let now = icon_button("view-refresh-symbolic", "Sync Now", false, |_| sync::sync_now());
                        now.set_sensitive(s.state != SyncState::Syncing);
                        row.add_suffix(&now);
                    }
                }
                let me = Rc::downgrade(self);
                let out = icon_button("system-log-out-symbolic", "Sign Out", false, move |_| {
                    let Some(me) = me.upgrade() else { return };
                    let weak = Rc::downgrade(&me);
                    bg(
                        || {
                            let account = feedback::signed_in();
                            feedback::forget();
                            sync::sync_now(); // the worker sees it's signed out
                            if let Some(a) = account {
                                feedback::sign_out_there(&a.token);
                            }
                        },
                        move |_| {
                            if let Some(me) = weak.upgrade() {
                                me.toast("Signed out. Your lists stay on this computer.");
                                me.refresh_account();
                            }
                        },
                    );
                });
                add("Sign out of this computer", "Your Liked Songs and playlists stay here as they are; they just stop syncing.").add_suffix(&out);
            }
        }
    }

    /// Google in the browser (as Rate's sign-in), then a sync at once.
    fn account_sign_in(self: &Rc<Self>, stop: Arc<AtomicBool>) {
        if SIGNING.with(|x| x.borrow().is_some()) {
            return;
        }
        stop.store(false, std::sync::atomic::Ordering::Relaxed);
        SIGNING.with(|x| *x.borrow_mut() = Some(stop.clone()));
        ERROR.with(|x| x.borrow_mut().take());
        self.refresh_account();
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
                SIGNING.with(|x| x.borrow_mut().take());
                let Some(me) = me.upgrade() else { return };
                match got {
                    Ok(_) => {
                        sync::turn_on();
                        me.toast("Signed in. Your Liked Songs and playlists will sync.");
                    }
                    Err(f) => {
                        ERROR.with(|x| *x.borrow_mut() = Some(f.sign_in_words()));
                        me.toast(&f.sign_in_words());
                    }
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
