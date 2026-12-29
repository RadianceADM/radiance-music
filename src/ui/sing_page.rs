//! Sing (#1758): the song with your own voice on the mic. Big lyrics, the pitch lane under them (the
//! guide melody's notes and your voice's line), a mic meter, and the bar: Key, Transpose, Auto-tune,
//! Reverb, Guide voice, Mic level, Record. The first Sing asks Headphones or Speakers; a song not split
//! yet is split first (a few seconds), then Sing starts by itself; the song's end shows the score.

use super::*;
use radiance_core::karaoke::key::{Key, Scale, NOTE_NAMES};
use radiance_core::sing::SungLine;
use radiance_engine::karaoke::session::{self, Say, Session, LANE_AFTER, LANE_BEFORE};
use radiance_engine::karaoke::{self as karaoke, SongForSing};

pub const CSS: &str = "
.sing-page { padding: 12px 18px 14px 18px; }
.sing-now { font-size: 2.4em; font-weight: 800; }
.sing-next { font-size: 1.35em; font-weight: 700; opacity: 0.45; }
.sing-page.narrow .sing-now { font-size: 1.8em; }
.sing-page.narrow .sing-next { font-size: 1.15em; }
.sing-page.wide .sing-now { font-size: 4.4em; }
.sing-page.wide .sing-next { font-size: 2.2em; }
.sing-page banner > revealer > widget { border-radius: 12px; }
.sing-lane { border-radius: 16px; background: alpha(currentColor, 0.05); }
.sing-bar { border-radius: 16px; padding: 6px; background: alpha(currentColor, 0.06); }
.sing-bar button, .sing-bar menubutton > button { border-radius: 12px; }
.sing-score { font-size: 4em; font-weight: 800; }
levelbar.sing-meter trough { min-height: 8px; border-radius: 4px; }
levelbar.sing-meter block { min-height: 8px; border-radius: 4px; }
levelbar.sing-meter block.filled { background: #F38A35; }
";

/// The words Sing shows (the GTK app is in English).
const DONE: &str = "Done Singing";
const SPLIT_FIRST: &str = "Split this song to sing it";
const SPLIT_FIRST_BODY: &str = "Sing needs the song's Music and Vocals apart (a few seconds, on this computer). It starts by itself when they're ready.";
const SPLITTING: &str = "Splitting the song… Sing starts by itself when it's ready.";
const CANT_SPLIT: &str = "This song can't be split here right now (no internet for the splitter's first download). Try again when you're online.";
const USE_MONITOR: &str = "Use the Interface's Monitor";
const ASK_TITLE: &str = "Headphones or Speakers?";
const ASK_BODY: &str = "With speakers, the mic can hear the song and howl. Sing then leaves your voice to the interface's own monitor (Hear Myself off) and guards against feedback. You can change it in Microphone settings.";

/// The song being sung, with what this page adds to the shared session.
struct Sung {
    session: Session,
    lines: Vec<SungLine>,
    /// A screenshot's fixed moment (no player).
    shot_at: Option<f64>,
}

struct View {
    page: gtk::Box,
    bar: gtk::FlowBox,
    states: gtk::Stack,
    title: gtk::Label,
    now: gtk::Label,
    next: gtk::Label,
    lane: gtk::DrawingArea,
    meter: gtk::LevelBar,
    banner: adw::Banner,
    key_label: gtk::Label,
    key_pop: gtk::Popover,
    tune_pop: gtk::Popover,
    semis_label: gtk::Label,
    tune: gtk::Switch,
    strength: gtk::Scale,
    humanize: gtk::Scale,
    reverb: gtk::Scale,
    guide: gtk::Scale,
    level: gtk::Scale,
    hear: gtk::ToggleButton,
    record: gtk::ToggleButton,
    split_note: gtk::Label,
    split_button: gtk::Button,
    split_ring: adw::Spinner,
}

/// What Sing changed on the player, to put back when it closes.
#[derive(Default)]
struct Before {
    /// The Vocals slider before Sing turned the singer down.
    vocals: Option<f64>,
    /// The song was moved to Sing's output (the mic's interface).
    output: Option<String>,
}

thread_local! {
    static BEFORE: RefCell<Before> = RefCell::default();
    /// The song whose "split it first" is up, and whether Headphones or Speakers is being asked.
    static UNSPLIT: RefCell<Option<String>> = const { RefCell::new(None) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static VIEW: RefCell<Option<Rc<View>>> = const { RefCell::new(None) };
    static NOW: RefCell<Option<Sung>> = const { RefCell::new(None) };
    /// The mic running from the song that ended to the one that starts (the voice never stops between them).
    static CARRY: RefCell<Option<session::Carry>> = const { RefCell::new(None) };
}

fn view() -> Option<Rc<View>> {
    VIEW.with(|v| v.borrow().clone())
}

/// A button with its icon first, then its words.
fn icon_label(icon: &str, text: &str) -> (gtk::Box, gtk::Label) {
    let b = gtk::Box::builder().spacing(6).build();
    b.append(&gtk::Image::from_icon_name(icon));
    let l = gtk::Label::new(Some(text));
    b.append(&l);
    (b, l)
}

fn menu_button(icon: &str, text: &str, tip: &str, pop: &gtk::Popover) -> (gtk::MenuButton, gtk::Label) {
    let (child, label) = icon_label(icon, text);
    let b = gtk::MenuButton::builder().child(&child).tooltip_text(tip).popover(pop).css_classes(["flat"]).build();
    (b, label)
}

fn slider(lo: f64, hi: f64, step: f64, value: f64) -> gtk::Scale {
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, lo, hi, step);
    s.set_value(value);
    s.set_size_request(220, -1);
    s.set_draw_value(true);
    s
}

fn pop_with(rows: &[(&str, &gtk::Widget)]) -> gtk::Popover {
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(10).margin_bottom(10).margin_start(12).margin_end(12).build();
    for (title, w) in rows {
        col.append(&gtk::Label::builder().label(*title).xalign(0.0).css_classes(["heading"]).build());
        col.append(*w);
    }
    gtk::Popover::builder().child(&col).build()
}

impl Ui {
    /// Makes the Sing page (once, at the start) and the bar's Sing button.
    pub(super) fn add_sing_page(self: &Rc<Self>, sing_button: &gtk::Button) {
        let page = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).css_classes(["sing-page"]).build();
        // the top: back, the song, the score so far
        let top = gtk::Box::builder().spacing(10).build();
        let (back_child, _) = icon_label("go-previous-symbolic", DONE);
        let back = gtk::Button::builder().child(&back_child).tooltip_text("Stop singing: back to Now Playing").css_classes(["flat"]).build();
        top.append(&back);
        let title = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-3"]).build();
        top.append(&title);
        let (mic_child, _) = icon_label("audio-input-microphone-symbolic", "Microphone…");
        let mic_settings = gtk::Button::builder().child(&mic_child).tooltip_text("Microphone settings: input, output, delay").css_classes(["flat"]).build();
        mic_settings.set_action_name(Some("win.microphone"));
        top.append(&mic_settings);
        page.append(&top);
        let banner = adw::Banner::builder().revealed(false).build();
        page.append(&banner);

        // singing: the lyrics, the lane, the meter
        let singing = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).vexpand(true).build();
        let now = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["sing-now"]).build();
        let next = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["sing-next"]).build();
        // in the middle of what's left above the lane; a long line in a small window scrolls, never cuts the bar off
        let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).valign(gtk::Align::Center).build();
        words.append(&now);
        words.append(&next);
        singing.append(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).min_content_height(96).child(&words).build());
        let lane = gtk::DrawingArea::builder().height_request(150).hexpand(true).css_classes(["sing-lane"]).build();
        lane.set_draw_func(|area, cr, w, h| draw_lane(area, cr, w, h));
        singing.append(&lane);
        let meter_row = gtk::Box::builder().spacing(8).build();
        meter_row.append(&gtk::Image::from_icon_name("audio-input-microphone-symbolic"));
        let meter = gtk::LevelBar::builder().min_value(0.0).max_value(1.0).hexpand(true).valign(gtk::Align::Center).css_classes(["sing-meter"]).build();
        meter.set_tooltip_text(Some("Your mic's level"));
        meter_row.append(&meter);
        singing.append(&meter_row);

        // not split yet
        let unsplit = adw::StatusPage::builder().icon_name("audio-input-microphone-symbolic").title(SPLIT_FIRST).description(SPLIT_FIRST_BODY).vexpand(true).build();
        let unsplit_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).halign(gtk::Align::Center).build();
        let (split_child, _) = icon_label("edit-cut-symbolic", "Split and Sing");
        let split_button = gtk::Button::builder().child(&split_child).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
        let split_ring = adw::Spinner::builder().width_request(32).height_request(32).visible(false).halign(gtk::Align::Center).build();
        let split_note = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).visible(false).build();
        unsplit_box.append(&split_button);
        unsplit_box.append(&split_ring);
        unsplit_box.append(&split_note);
        unsplit.set_child(Some(&unsplit_box));

        let states = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).vexpand(true).build();
        states.add_named(&singing, Some("singing"));
        states.add_named(&unsplit, Some("unsplit"));
        page.append(&states);

        // the bar
        let bar = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(6).row_spacing(6).max_children_per_line(10).min_children_per_line(2).homogeneous(false).css_classes(["sing-bar"]).build();
        let key_grid = gtk::Grid::builder().row_spacing(4).column_spacing(4).build();
        let key_pop = gtk::Popover::builder().child(&key_grid).build();
        let (key_button, key_label) = menu_button("sing-key-symbolic", "Key", "The song's key: auto-tune keeps your voice on its notes", &key_pop);
        let less = gtk::Button::builder().icon_name("list-remove-symbolic").tooltip_text("Transpose down a semitone").css_classes(["flat", "circular"]).build();
        let more = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("Transpose up a semitone").css_classes(["flat", "circular"]).build();
        let semis_label = gtk::Label::builder().label("Transpose 0").width_chars(12).build();
        let transpose_box = gtk::Box::builder().spacing(2).build();
        transpose_box.append(&gtk::Image::from_icon_name("sing-transpose-symbolic"));
        transpose_box.append(&less);
        transpose_box.append(&semis_label);
        transpose_box.append(&more);
        let s = self.settings.borrow().mic.voice;
        let tune = gtk::Switch::builder().active(s.tune_on).halign(gtk::Align::Start).build();
        let strength = slider(0.0, 100.0, 5.0, (s.strength * 100.0) as f64);
        let humanize = slider(0.0, 100.0, 5.0, (s.humanize * 100.0) as f64);
        let tune_pop = pop_with(&[("Auto-tune", tune.upcast_ref()), ("Strength (gentle → hard)", strength.upcast_ref()), ("Humanize (keeps your vibrato)", humanize.upcast_ref())]);
        let (tune_button, _) = menu_button("sing-tune-symbolic", "Auto-tune", "Auto-tune: on or off, how hard, how human", &tune_pop);
        let reverb = slider(0.0, 100.0, 5.0, (s.reverb * 100.0) as f64);
        let (reverb_button, _) = menu_button("sing-reverb-symbolic", "Reverb", "The room around your voice", &pop_with(&[("Reverb on your voice", reverb.upcast_ref())]));
        let guide = slider(0.0, 100.0, 5.0, 0.0);
        let (guide_button, _) = menu_button("audio-speakers-symbolic", "Guide Voice", "The song's own singer, off to full", &pop_with(&[("Guide voice (the song's singer)", guide.upcast_ref())]));
        let level = slider(-12.0, 12.0, 1.0, s.gain_db as f64);
        let (level_button, _) = menu_button("audio-volume-high-symbolic", "Mic Level", "How loud your voice is (dB)", &pop_with(&[("Mic level (dB)", level.upcast_ref())]));
        let (hear_child, _) = icon_label("audio-headphones-symbolic", "Hear Myself");
        let hear = gtk::ToggleButton::builder().child(&hear_child).active(self.settings.borrow().mic.hear_myself).tooltip_text("Your voice through the app, with auto-tune and reverb. Best with headphones: on speakers it can howl").css_classes(["flat"]).build();
        let (rec_child, _) = icon_label("media-record-symbolic", "Record");
        let record = gtk::ToggleButton::builder().child(&rec_child).tooltip_text("Record your singing with the song (FLAC, in Music › Radiance Music › Karaoke)").css_classes(["flat"]).build();
        for w in [key_button.upcast_ref::<gtk::Widget>(), transpose_box.upcast_ref(), tune_button.upcast_ref(), reverb_button.upcast_ref(), guide_button.upcast_ref(), level_button.upcast_ref(), hear.upcast_ref(), record.upcast_ref()] {
            bar.append(w);
        }
        page.append(&bar);
        page.set_vexpand(true);

        let v = Rc::new(View { page: page.clone(), bar, states, title, now, next, lane, meter, banner, key_label, key_pop, tune_pop, semis_label, tune, strength, humanize, reverb, guide, level, hear, record, split_note, split_button, split_ring });
        VIEW.with(|x| *x.borrow_mut() = Some(v.clone()));
        self.fill_key_picker(&key_grid);
        // a short window: the page scrolls (as Now Playing does)
        let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&page).build();
        self.stack.add_named(&scroll, Some("sing"));

        // what each control does
        let me = Rc::downgrade(self);
        back.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.leave_sing();
            }
        });
        let me = Rc::downgrade(self);
        sing_button.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.open_sing();
            }
        });
        let me = Rc::downgrade(self);
        less.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.transpose_by(-1);
            }
        });
        let me = Rc::downgrade(self);
        more.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.transpose_by(1);
            }
        });
        for s in [&v.strength, &v.humanize, &v.reverb, &v.level] {
            let me = Rc::downgrade(self);
            s.connect_value_changed(move |_| {
                if let Some(me) = me.upgrade() {
                    me.sing_voice_changed();
                }
            });
        }
        let me = Rc::downgrade(self);
        v.hear.connect_toggled(move |b| {
            if let Some(me) = me.upgrade() {
                if me.settings.borrow().mic.hear_myself == b.is_active() {
                    return; // (it follows the settings: changed in Microphone)
                }
                {
                    let mut s = me.settings.borrow_mut();
                    s.mic.hear_myself = b.is_active();
                    settings::save(&s);
                }
                me.sing_mic_changed(false);
            }
        });
        let me = Rc::downgrade(self);
        v.tune.connect_active_notify(move |_| {
            if let Some(me) = me.upgrade() {
                me.sing_voice_changed();
            }
        });
        let me = Rc::downgrade(self);
        v.guide.connect_value_changed(move |s| {
            if let Some(me) = me.upgrade() {
                me.part_gains.borrow_mut().insert("vocals".into(), s.value() / 100.0);
                me.apply_mix();
            }
        });
        let me = Rc::downgrade(self);
        v.banner.connect_button_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.use_the_monitor();
            }
        });
        let me = Rc::downgrade(self);
        v.record.connect_toggled(move |b| {
            if let Some(me) = me.upgrade() {
                me.record_toggled(b.is_active());
            }
        });
        let me = Rc::downgrade(self);
        v.split_button.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.split_for_sing();
            }
        });
        // a frame now and then while Sing is open: the lyrics, the lane, the meter, the mic's news
        let me = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(33), move || {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            if me.stack.visible_child_name().as_deref() == Some("sing") {
                me.sing_frame();
            } else {
                me.sing_closed(); // another page opened: the mic isn't left on behind it
            }
            glib::ControlFlow::Continue
        });
    }

    /// The key picker: 12 roots × major and minor (six to a row: it fits a small window), and All Notes.
    fn fill_key_picker(self: &Rc<Self>, grid: &gtk::Grid) {
        for (block, minor) in [(0, false), (3, true)] {
            grid.attach(&gtk::Label::builder().label(if minor { "Minor" } else { "Major" }).css_classes(["heading"]).xalign(0.0).build(), 0, block, 6, 1);
            for root in 0..12u8 {
                let b = gtk::Button::builder().label(format!("{}{}", NOTE_NAMES[root as usize], if minor { "m" } else { "" })).css_classes(["flat"]).build();
                let me = Rc::downgrade(self);
                b.connect_clicked(move |_| {
                    if let Some(me) = me.upgrade() {
                        me.key_chosen(Some(Key { root, minor }));
                    }
                });
                grid.attach(&b, (root % 6) as i32, block + 1 + (root / 6) as i32, 1, 1);
            }
        }
        let (all_child, _) = icon_label("view-app-grid-symbolic", "All Notes (no key)");
        let all = gtk::Button::builder().child(&all_child).css_classes(["flat"]).build();
        let me = Rc::downgrade(self);
        all.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.key_chosen(None);
            }
        });
        grid.attach(&all, 0, 6, 6, 1);
    }

    /// The bar's Sing button: Sing for the song playing.
    pub(super) fn open_sing(self: &Rc<Self>) {
        let Some(t) = self.current.borrow().clone() else {
            self.toast("Play a song first, then tap Sing");
            return;
        };
        self.stack.set_visible_child_name("sing");
        if NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.session.song.key() == t.key())) {
            return;
        }
        self.stop_session();
        if self.settings.borrow().mic.headphones.is_none() && std::env::var_os("RADIANCE_SHOT").is_none() {
            self.ask_headphones(t);
            return;
        }
        self.begin_sing(&t, true);
    }

    /// The first Sing: headphones or speakers.
    fn ask_headphones(self: &Rc<Self>, t: Track) {
        ASKING.set(true);
        let ask = adw::AlertDialog::new(Some(ASK_TITLE), Some(ASK_BODY));
        ask.add_response("speakers", "Speakers");
        ask.add_response("headphones", "Headphones");
        ask.set_response_appearance("headphones", adw::ResponseAppearance::Suggested);
        ask.set_default_response(Some("headphones"));
        ask.set_close_response("headphones");
        let me = Rc::downgrade(self);
        ask.connect_response(None, move |_, r| {
            ASKING.set(false);
            let Some(me) = me.upgrade() else { return };
            let phones = r == "headphones";
            {
                let mut s = me.settings.borrow_mut();
                s.mic.headphones = Some(phones);
                s.mic.hear_myself = phones;
                settings::save(&s);
            }
            me.begin_sing(&t, true);
        });
        ask.present(Some(&self.window));
    }

    /// Sing for `t`: split first if it must be, else its key and guide, the mic, the guide voice down.
    /// `auto`: a song not split yet is split by itself when it can be (a tap on Sing, or a song that plays);
    /// not for a song passed by while nothing plays.
    fn begin_sing(self: &Rc<Self>, t: &Track, auto: bool) {
        let Some(v) = view() else { return };
        v.title.set_label(&format!("{} · {}", t.title, t.artist));
        v.banner.set_revealed(false);
        let Some(vocals) = split::ready_part(t, "vocals") else {
            CARRY.set(None);
            UNSPLIT.set(Some(t.key()));
            v.states.set_visible_child_name("unsplit");
            v.bar.set_visible(false); // nothing to set yet
            v.split_button.set_visible(true);
            v.split_ring.set_visible(false);
            v.split_note.set_visible(false);
            if auto && std::env::var_os("RADIANCE_SHOT").is_none() {
                self.split_for_sing();
            }
            return;
        };
        UNSPLIT.set(None);
        v.states.set_visible_child_name("singing");
        v.bar.set_visible(true);
        let mut session = Session::new(t.clone());
        // the mic of the song before goes on, if its settings are the same (the key of the voice follows when found)
        if let Some(c) = CARRY.take() {
            session.adopt(c, &self.settings.borrow().mic);
        }
        NOW.with(|n| {
            // (sing_frame takes the lyrics, and again when they come later)
            *n.borrow_mut() = Some(Sung { session, lines: Vec::new(), shot_at: None })
        });
        // the guide voice starts off (the singer's part is yours); the next songs keep it where it's put
        if BEFORE.with_borrow(|b| b.vocals.is_none()) {
            let was = self.part_gains.borrow().get("vocals").copied().unwrap_or(1.0);
            BEFORE.with_borrow_mut(|b| b.vocals = Some(was));
            v.guide.set_value(0.0);
        }
        self.part_gains.borrow_mut().insert("vocals".into(), v.guide.value() / 100.0);
        self.apply_mix();
        v.semis_label.set_label("Transpose 0");
        self.show_key();
        // the key and the guide melody (a few seconds the first time), then the mic
        let music = split::ready_part(t, "music").or_else(|| t.file.as_ref().map(std::path::PathBuf::from)).or_else(|| split::ready_part(t, "other"));
        let (key, vocals) = (t.key(), vocals);
        let me = Rc::downgrade(self);
        let song_key = t.key();
        bg(
            move || match music {
                Some(m) => karaoke::prepare(&key, &m, &vocals),
                None => Err("the song's music part isn't here".into()),
            },
            move |found: Result<SongForSing, String>| {
                let Some(me) = me.upgrade() else { return };
                let here = NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.session.song.key() == song_key));
                if !here {
                    return;
                }
                match found {
                    Ok(data) => {
                        NOW.with(|n| {
                            if let Some(s) = n.borrow_mut().as_mut() {
                                s.session.ready(data);
                            }
                        });
                    }
                    Err(e) => {
                        crate::log::note(&format!("sing: no key or guide: {e}"));
                        me.key_chosen(None); // sung with all notes
                    }
                }
                me.show_key();
                // a mic that goes on from the song before takes this song's key now; else it starts
                if NOW.with_borrow(|n| n.as_ref().is_some_and(|s| s.session.has_mic())) {
                    me.tell_the_mic();
                } else {
                    me.start_mic();
                }
            },
        );
    }

    /// The mic, as Microphone settings say (started off the window's thread: drivers take their time);
    /// its news comes to sing_frame. The song goes over to the same output.
    fn start_mic(self: &Rc<Self>) {
        let mut s = self.settings.borrow().mic.clone();
        s.voice = self.voice_now();
        let Some(n) = NOW.with_borrow_mut(|n| n.as_mut().map(|x| x.session.starting())) else { return };
        let me = Rc::downgrade(self);
        bg(
            move || session::start_mic(s),
            move |started| {
                let Some(me) = me.upgrade() else { return };
                let out = started.output.clone();
                let mut mic = me.settings.borrow().mic.clone();
                mic.voice = me.voice_now();
                // (Sing closed, another song, or a newer start meanwhile: this one stops again)
                if NOW.with_borrow_mut(|x| x.as_mut().is_some_and(|x| x.session.started(n, started, &mic))) {
                    me.song_to_output(out);
                }
            },
        );
    }

    /// The song on `out` (Sing's output; None: where it always plays), from where it is, if it isn't yet.
    fn song_to_output(self: &Rc<Self>, out: Option<String>) {
        if BEFORE.with_borrow(|b| b.output == out) {
            return;
        }
        BEFORE.with_borrow_mut(|b| b.output = out.clone());
        radiance_engine::player::set_sing_output(out);
        let Some(t) = self.current.borrow().clone() else { return };
        let playing = self.player.borrow().as_ref().is_some_and(|p| p.playing());
        if playing && self.on_stems.get() {
            let at = self.player.borrow().as_ref().and_then(|p| p.position()).unwrap_or(0.0);
            self.start_parts(&t, at, true);
        }
    }

    /// Microphone settings changed while singing: `device`: the input, channel or output (the mic starts again).
    pub(super) fn sing_mic_changed(self: &Rc<Self>, device: bool) {
        if let Some(v) = view() {
            let on = self.settings.borrow().mic.hear_myself;
            v.hear.set_active(on);
        }
        if !NOW.with_borrow(|n| n.as_ref().is_some_and(|s| s.session.data.is_some() || s.session.has_mic())) {
            return;
        }
        if device {
            self.start_mic();
        } else {
            self.tell_the_mic();
        }
    }

    /// The running mic takes the settings as they are now.
    fn tell_the_mic(&self) {
        let mut s = self.settings.borrow().mic.clone();
        s.voice = self.voice_now();
        NOW.with_borrow_mut(|n| {
            if let Some(x) = n.as_mut() {
                x.session.changed(&s);
            }
        });
    }

    /// The late output's way out: your voice by the interface's own monitor, the effects in recordings only.
    fn use_the_monitor(self: &Rc<Self>) {
        {
            let mut s = self.settings.borrow_mut();
            s.mic.hear_myself = false;
            settings::save(&s);
        }
        self.sing_mic_changed(false);
        self.toast("Hear Myself is off: turn the interface's Direct Monitor on to hear your voice");
    }

    /// The voice's settings as the bar says (the scale: the song's key, transposed, or all notes).
    fn voice_now(&self) -> radiance_core::karaoke::voice::VoiceSettings {
        let mut s = self.settings.borrow().mic.voice;
        if let Some(v) = view() {
            s.tune_on = v.tune.is_active();
            s.strength = (v.strength.value() / 100.0) as f32;
            s.humanize = (v.humanize.value() / 100.0) as f32;
            s.reverb = (v.reverb.value() / 100.0) as f32;
            s.gain_db = v.level.value() as f32;
        }
        s.scale = NOW.with_borrow(|n| n.as_ref().map(|x| x.session.scale()).unwrap_or(Scale::Chromatic));
        s
    }

    /// A voice control moved: the mic takes it now, Settings keep it.
    fn sing_voice_changed(&self) {
        self.tell_the_mic();
        let v = self.voice_now();
        let mut s = self.settings.borrow_mut();
        s.mic.voice = radiance_core::karaoke::voice::VoiceSettings { scale: Scale::Chromatic, ..v };
        settings::save(&s);
    }

    fn show_key(&self) {
        if let Some(v) = view() {
            v.key_label.set_label(&NOW.with_borrow(|n| n.as_ref().map(|x| x.session.key_text())).unwrap_or_else(|| "Key".into()));
        }
    }

    /// The key picker: the singer's own key for this song (kept), or all notes.
    fn key_chosen(&self, key: Option<Key>) {
        NOW.with_borrow_mut(|n| {
            if let Some(x) = n.as_mut() {
                x.session.pick_key(key);
            }
        });
        if let Some(v) = view() {
            v.key_pop.popdown();
        }
        self.show_key();
        self.sing_voice_changed();
    }

    /// Transpose by a semitone (−6…+6): the song, the key, the guide line.
    fn transpose_by(&self, d: i8) {
        let Some(semis) = NOW.with_borrow_mut(|n| {
            let x = n.as_mut()?;
            x.session.transpose_by(d);
            Some(x.session.semis)
        }) else {
            return;
        };
        if let Some(v) = view() {
            v.semis_label.set_label(&format!("Transpose {}{semis}", if semis > 0 { "+" } else { "" }));
        }
        self.show_key();
        self.sing_voice_changed();
    }

    fn record_toggled(&self, on: bool) {
        // (nothing is being sung: the button goes back up)
        let done = NOW.with_borrow_mut(|n| n.as_mut().map(|x| if on { x.session.record().map(|()| None) } else { Ok(x.session.stop_recording()) }));
        match done {
            Some(Ok(kept)) => self.recording_kept(kept),
            Some(Err(e)) => {
                self.toast(&format!("Recording couldn't start: {e}"));
                if let Some(v) = view() {
                    v.record.set_active(false);
                }
            }
            None => {
                if let (true, Some(v)) = (on, view()) {
                    v.record.set_active(false);
                }
            }
        }
    }

    fn recording_kept(&self, done: Option<Result<std::path::PathBuf, String>>) {
        match done {
            Some(Ok(file)) => {
                if let Some(name) = file.file_name() {
                    self.toast(&format!("Recording kept: {}", name.to_string_lossy()));
                }
            }
            Some(Err(e)) => self.toast(&format!("The recording failed: {e}")),
            None => {}
        }
    }

    /// Splits the song for Sing (the fast split), then Sing starts by itself.
    fn split_for_sing(self: &Rc<Self>) {
        let Some(t) = NOW.with_borrow(|n| n.as_ref().map(|x| x.session.song.clone())).or_else(|| self.current.borrow().clone()) else { return };
        let Some(v) = view() else { return };
        if !self.can_split_two() {
            v.split_note.set_label(CANT_SPLIT);
            v.split_note.set_visible(true);
            return;
        }
        self.split_as(&t, true);
        v.split_button.set_visible(false);
        v.split_ring.set_visible(true);
        v.split_note.set_label(SPLITTING);
        v.split_note.set_visible(true);
        let me = Rc::downgrade(self);
        let key = t.key();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            let still = me.stack.visible_child_name().as_deref() == Some("sing") && me.current.borrow().as_ref().is_some_and(|c| c.key() == key);
            if !still {
                return glib::ControlFlow::Break;
            }
            if split::ready_part(&t, "vocals").is_some() {
                me.begin_sing(&t, true);
                return glib::ControlFlow::Break;
            }
            // it stopped without its parts: back to the button, with why (not tried again by itself)
            if !me.fast_busy(&t) {
                if let Some(v) = view() {
                    v.split_ring.set_visible(false);
                    v.split_button.set_visible(true);
                    v.split_note.set_label("The song couldn't be split. Try again.");
                    v.split_note.set_visible(true);
                }
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    /// Done Singing: the mic off, the song as it was, back to Now Playing.
    pub(super) fn leave_sing(self: &Rc<Self>) {
        self.sing_closed();
        self.stack.set_visible_child_name("playing");
    }

    /// Sing isn't open (any more): the mic off, and the song as it was before.
    fn sing_closed(self: &Rc<Self>) {
        self.stop_session();
        CARRY.set(None);
        UNSPLIT.set(None);
        if let Some(vocals) = BEFORE.with_borrow_mut(|b| b.vocals.take()) {
            self.part_gains.borrow_mut().insert("vocals".into(), vocals);
            self.show_mixer_values();
            self.apply_mix();
            self.song_to_output(None);
        }
    }

    /// Ends this song's singing (the song changed or ended, or Sing closed): the mic and a recording stop;
    /// a song sung to its end gets its score card.
    fn stop_session(self: &Rc<Self>) {
        self.stop_session_keeping(false);
    }

    /// stop_session, but with `keep_mic` the mic goes on for the next song's Sing (Sing closed: it stops).
    fn stop_session_keeping(self: &Rc<Self>, keep_mic: bool) {
        let Some(Sung { session: mut s, shot_at, .. }) = NOW.with(|n| n.borrow_mut().take()) else { return };
        let total = s.score();
        self.recording_kept(s.stop_recording());
        CARRY.set(if keep_mic { s.take_mic() } else { None });
        if let Some(v) = view() {
            v.record.set_active(false); // (its handler finds no session: nothing more)
            v.banner.set_revealed(false);
        }
        if s.sang && shot_at.is_none() && s.sung_through() {
            self.score_card(&s.song, total);
        }
    }

    /// The song's score, and its best.
    fn score_card(&self, song: &Track, total: u8) {
        let (_, best, new_best) = session::scored(&song.key(), total);
        let body = if new_best { "Your best for this song!".to_string() } else { format!("Your best for this song: {best}") };
        let card = adw::AlertDialog::new(Some(&format!("You sang “{}”", song.title)), Some(&body));
        card.set_extra_child(Some(&gtk::Label::builder().label(total.to_string()).css_classes(["sing-score"]).build()));
        card.add_response("ok", "OK");
        card.present(Some(&self.window));
        // the next song may be on already: the card steps aside by itself
        let card = card.downgrade();
        glib::timeout_add_local_once(Duration::from_secs(10), move || {
            if let Some(c) = card.upgrade() {
                c.close();
            }
        });
    }

    /// One frame of Sing: the mic's news, the lyrics, the lane, the meter; the song's end.
    fn sing_frame(self: &Rc<Self>) {
        let Some(v) = view() else { return };
        fit(&v, self.window.height());
        let at = NOW.with(|n| n.borrow().as_ref().and_then(|s| s.shot_at)).or_else(|| self.player.borrow().as_ref().and_then(|p| p.position()));
        let Some(at) = at else {
            // the last song is over (nothing plays any more): its score
            let over = !self.player.borrow().as_ref().is_some_and(|p| p.playing());
            if over && NOW.with_borrow(|n| n.as_ref().is_some_and(|s| s.session.last_at > 0.0)) {
                self.stop_session();
            }
            return;
        };
        // no singing yet, or the last song is over: Sing starts for the song playing
        if NOW.with_borrow(|n| n.is_none()) {
            let Some(t) = self.current.borrow().clone() else { return };
            let playing = self.player.borrow().as_ref().is_some_and(|p| p.playing());
            let asked = UNSPLIT.with_borrow(|u| u.as_deref() == Some(t.key().as_str()));
            if playing && !asked && !ASKING.get() && std::env::var_os("RADIANCE_SHOT").is_none() {
                self.begin_sing(&t, true);
            }
            return;
        }
        // the song moved on to another, or started over (repeat): its score, then Sing for the one playing
        let changed = NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.shot_at.is_none() && (self.current.borrow().as_ref().is_some_and(|c| c.key() != s.session.song.key()) || s.session.started_over(at))));
        if changed {
            let next = self.current.borrow().clone();
            self.stop_session_keeping(next.is_some());
            if let Some(t) = next {
                let playing = self.player.borrow().as_ref().is_some_and(|p| p.playing());
                self.begin_sing(&t, playing);
            }
            return;
        }
        let mic = self.settings.borrow().mic.clone();
        NOW.with(|n| {
            let mut n = n.borrow_mut();
            let Some(s) = n.as_mut() else { return };
            s.session.tick(at, &mic);
            // the lyrics can come after Sing opens
            let theirs = self.lyric_lines.borrow();
            let same = s.lines.len() == theirs.len() && s.lines.first().map(|l| &l.line.text) == theirs.first().map(|l| &l.line.text);
            if s.shot_at.is_none() && !same {
                s.lines = theirs.iter().map(|l| SungLine { line: l.line.clone(), head: l.head.clone(), spans: l.spans.clone() }).collect();
            }
            // the lyrics: the line sung now (its sung words lit) and the next
            let lit = radiance_core::sing::sung(&s.lines, at);
            match lit.last() {
                Some(&(i, chars)) => {
                    let text = &s.lines[i].line.text;
                    let (done, rest): (String, String) = (text.chars().take(chars).collect(), text.chars().skip(chars).collect());
                    v.now.set_markup(&format!("<span foreground=\"#f6c453\">{}</span>{}", glib::markup_escape_text(&done), glib::markup_escape_text(&rest)));
                    v.next.set_label(s.lines.get(i + 1).map(|l| l.line.text.as_str()).unwrap_or(""));
                }
                None => {
                    v.now.set_label(if s.lines.is_empty() { "♪" } else { "" });
                    v.next.set_label(s.lines.iter().find(|l| l.line.start > at).map(|l| l.line.text.as_str()).unwrap_or(""));
                }
            }
            let say = s.session.say();
            if let Some(say) = say {
                v.banner.set_button_label((say == Say::Late).then_some(USE_MONITOR));
                v.banner.set_title(say.text());
            }
            v.banner.set_revealed(say.is_some());
        });
        let level = session::level();
        v.meter.set_value(v.meter.value() * 0.7 + level as f64 * 0.3);
        v.lane.queue_draw();
        // the song ended (the player stops at its end, or the next song comes: see above)
        let ended = self.player.borrow().as_ref().is_some_and(|p| !p.playing()) && self.duration_known().is_some_and(|d| at >= d - 0.5);
        if ended && NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.shot_at.is_none())) {
            self.stop_session();
        }
    }

    fn duration_known(&self) -> Option<f64> {
        self.player.borrow().as_ref().and_then(|p| p.duration())
    }

    /// Developer runs (RADIANCE_DEV_ACTS): Sing's own buttons, and where it stands in the log.
    pub(super) fn act_sing(self: &Rc<Self>, what: &str) {
        match what {
            "open" => self.open_sing(),
            "up" => self.transpose_by(1),
            "record" => {
                if let Some(v) = view() {
                    v.record.set_active(!v.record.is_active());
                }
            }
            "leave" => self.leave_sing(),
            _ => {}
        }
        let state = NOW.with_borrow(|n| {
            n.as_ref().map(|x| {
                let s = &x.session;
                let sung = s.sung.iter().filter(|(_, m)| m.is_some()).count();
                format!("mic {}, {}, {} guide notes, {} of {} pitches sung, score {}, {} semitones, says {:?}, {} lines", s.has_mic(), s.key_text(), s.data.as_ref().map(|d| d.guide.len()).unwrap_or(0), sung, s.sung.len(), s.score(), s.semis, s.say(), x.lines.len())
            })
        });
        crate::log::note(&format!("sing: {what}: {}; vocals slider {:?}, at {:?}", state.unwrap_or_else(|| "not singing".into()), self.part_gains.borrow().get("vocals"), self.player.borrow().as_ref().and_then(|p| p.position())));
    }

    /// Screenshots: Sing in a state (singing, howl, lost, unsplit, score), with a made-up moment of a song.
    pub fn shot_sing(self: &Rc<Self>, state: &str) {
        self.stack.set_visible_child_name("sing");
        let Some(v) = view() else { return };
        let t = self.current.borrow().clone().unwrap_or_else(|| Track { source: Source::YouTube, id: "shot".into(), title: "Bituin sa Gabi".into(), artist: "Ana Reyes".into(), album: String::new(), seconds: 214, art: String::new(), format: String::new(), file: None, video: false, genres: None });
        v.title.set_label(&format!("{} · {}", t.title, t.artist));
        if state == "unsplit" {
            v.states.set_visible_child_name("unsplit");
            v.bar.set_visible(false); // nothing to set yet
            return;
        }
        v.states.set_visible_child_name("singing");
        v.bar.set_visible(true);
        let (session, lines) = session::sample(t.clone(), state);
        let at = session.last_at;
        NOW.with(|n| *n.borrow_mut() = Some(Sung { session, lines, shot_at: Some(at) }));
        v.meter.set_value(0.55);
        self.show_key();
        // (popovers are windows of their own: caught with the whole screen)
        if let Some(pop) = match state {
            "key" => Some(v.key_pop.clone()),
            "tune" => Some(v.tune_pop.clone()),
            _ => None,
        } {
            pop.set_autohide(false); // (nothing has the keyboard on the build server)
            glib::timeout_add_local_once(Duration::from_secs(3), move || pop.popup());
        }
        if state == "score" {
            self.score_card(&Track { id: "shot-score".into(), ..t }, 87);
        }
    }
}

/// The page for its width: smaller words and lane in a small window, big ones on a TV.
fn fit(v: &View, window_height: i32) {
    let w = v.page.width();
    for (class, on, lane) in [("narrow", w < 700 || window_height < 660, 96), ("wide", w >= 1400, 240)] {
        if on != v.page.has_css_class(class) {
            if on {
                v.page.add_css_class(class);
            } else {
                v.page.remove_css_class(class);
            }
            v.lane.set_height_request(if on { lane } else { 150 });
        }
    }
}

/// The pitch lane: the guide's notes as rounded bars, your voice as a line, the moment now as a soft line.
/// With reduced motion the lane turns a page every few seconds instead of sliding.
fn draw_lane(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: i32, h: i32) {
    let (w, h) = (w as f64, h as f64);
    NOW.with(|n| {
        let n = n.borrow();
        let Some(Sung { session: s, .. }) = n.as_ref() else { return };
        let calm = !area.settings().is_gtk_enable_animations();
        let span = LANE_BEFORE + LANE_AFTER;
        let from = if calm { (s.last_at / span).floor() * span } else { s.last_at - LANE_BEFORE };
        let x_of = |t: f64| (t - from) / span * w;
        let guide = s.lane(from, from + span);
        let (lo, hi) = session::lane_range(&guide);
        let y_of = |m: f32| h - ((m - lo) / (hi - lo)) as f64 * h;
        let fg = area.color();
        // the guide's notes
        for g in &guide {
            let (x0, x1) = (x_of(g.start).max(0.0), x_of(g.end).min(w));
            let y = y_of(g.midi);
            rounded(cr, x0, y - 6.0, (x1 - x0).max(4.0), 12.0, 6.0);
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.22);
            let _ = cr.fill();
        }
        // your voice
        cr.set_source_rgba(0.965, 0.769, 0.325, 0.95);
        cr.set_line_width(4.0);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        let mut drawing = false;
        for (t, m) in s.line(from, from + span) {
            let Some(m) = m else {
                drawing = false;
                continue;
            };
            let (x, y) = (x_of(t), y_of(m));
            if drawing {
                cr.line_to(x, y);
            } else {
                cr.move_to(x, y);
                drawing = true;
            }
        }
        let _ = cr.stroke();
        // now
        let x = x_of(s.last_at);
        cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.35);
        cr.set_line_width(2.0);
        cr.move_to(x, 8.0);
        cr.line_to(x, h - 8.0);
        let _ = cr.stroke();
    });
}

fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi / 2.0);
    cr.arc(x + r, y + h - r, r, pi / 2.0, pi);
    cr.arc(x + r, y + r, r, pi, 3.0 * pi / 2.0);
    cr.close_path();
}
