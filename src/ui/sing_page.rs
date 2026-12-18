//! Sing (#1758): the song with your own voice on the mic. Big lyrics, the pitch lane under them (the
//! guide melody's notes and your voice's line), a mic meter, and the bar: Key, Transpose, Auto-tune,
//! Reverb, Guide voice, Mic level, Record. The first Sing asks Headphones or Speakers; a song not split
//! yet is split first (a few seconds), then Sing starts by itself; the song's end shows the score.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering as AtOrd};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

use super::*;
use radiance_core::karaoke::guide::GuideNote;
use radiance_core::karaoke::howl::HowlState;
use radiance_core::karaoke::key::{Key, Scale, NOTE_NAMES};
use radiance_core::karaoke::score::Scorer;
use radiance_core::sing::SungLine;
use radiance_engine::karaoke::mic::{self, Mic, SingEvent};
use radiance_engine::karaoke::{self as karaoke, record, transpose, SongForSing};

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
const HOWL: &str = "Feedback: move the mic away or turn the speakers down";
const MIC_LOST: &str = "Microphone disconnected. Plug it back in: Sing carries on by itself.";
const FAR: &str = "Your voice comes back late through this output. The interface's own monitor has no delay (turn its Direct Monitor on).";
const USE_MONITOR: &str = "Use the Interface's Monitor";
const NO_MIC: &str = "No microphone found. Plug one in, then choose it in Microphone settings.";
const ASK_TITLE: &str = "Headphones or Speakers?";
const ASK_BODY: &str = "With speakers, the mic can hear the song and howl. Sing then leaves your voice to the interface's own monitor (Hear Myself off) and guards against feedback. You can change it in Microphone settings.";

/// The mic's level (0–1, as f32 bits), from its thread.
static LEVEL: AtomicU32 = AtomicU32::new(0);

/// Sing while it's open.
struct Session {
    song: Track,
    mic: Option<Mic>,
    events: Option<Receiver<SingEvent>>,
    data: Option<SongForSing>,
    lines: Vec<SungLine>,
    scorer: Option<Scorer>,
    /// Your voice's pitch over the last seconds: (song time, MIDI).
    sung: VecDeque<(f64, Option<f32>)>,
    semis: i8,
    /// "All notes" chosen instead of the song's key.
    all_notes: bool,
    /// Your voice was heard in this song (a score is worth showing).
    sang: bool,
    recording: Option<std::path::PathBuf>,
    howl: HowlState,
    lost: bool,
    far: bool,
    last_at: f64,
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
    /// Counts the mic's starts: only the newest one counts.
    static STARTS: Cell<u32> = const { Cell::new(0) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static VIEW: RefCell<Option<Rc<View>>> = const { RefCell::new(None) };
    static NOW: RefCell<Option<Session>> = const { RefCell::new(None) };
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

/// Seconds a song's beginning is from a guide note, to draw (s).
const LANE_BEFORE: f64 = 3.0;
const LANE_AFTER: f64 = 4.0;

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
        let (rec_child, _) = icon_label("media-record-symbolic", "Record");
        let record = gtk::ToggleButton::builder().child(&rec_child).tooltip_text("Record your singing with the song (FLAC, in Music › Radiance Music › Karaoke)").css_classes(["flat"]).build();
        for w in [key_button.upcast_ref::<gtk::Widget>(), transpose_box.upcast_ref(), tune_button.upcast_ref(), reverb_button.upcast_ref(), guide_button.upcast_ref(), level_button.upcast_ref(), record.upcast_ref()] {
            bar.append(w);
        }
        page.append(&bar);
        page.set_vexpand(true);

        let v = Rc::new(View { page: page.clone(), bar, states, title, now, next, lane, meter, banner, key_label, key_pop, tune_pop, semis_label, tune, strength, humanize, reverb, guide, level, record, split_note, split_button, split_ring });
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
        if NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.song.key() == t.key())) {
            return;
        }
        self.stop_session();
        if self.settings.borrow().mic.headphones.is_none() && std::env::var_os("RADIANCE_SHOT").is_none() {
            self.ask_headphones(t);
            return;
        }
        self.begin_sing(&t);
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
            me.begin_sing(&t);
        });
        ask.present(Some(&self.window));
    }

    /// Sing for `t`: split first if it must be, else its key and guide, the mic, the guide voice down.
    fn begin_sing(self: &Rc<Self>, t: &Track) {
        let Some(v) = view() else { return };
        v.title.set_label(&format!("{} · {}", t.title, t.artist));
        v.banner.set_revealed(false);
        let Some(vocals) = split::ready_part(t, "vocals") else {
            UNSPLIT.set(Some(t.key()));
            v.states.set_visible_child_name("unsplit");
            v.bar.set_visible(false); // nothing to set yet
            v.split_button.set_visible(true);
            v.split_ring.set_visible(false);
            v.split_note.set_visible(false);
            return;
        };
        UNSPLIT.set(None);
        v.states.set_visible_child_name("singing");
        v.bar.set_visible(true);
        NOW.with(|n| {
            *n.borrow_mut() = Some(Session {
                song: t.clone(),
                mic: None,
                events: None,
                data: None,
                lines: Vec::new(), // (sing_frame takes them, and again when they come later)
                scorer: None,
                sung: VecDeque::new(),
                semis: 0,
                all_notes: false,
                sang: false,
                recording: None,
                howl: HowlState::Quiet,
                lost: false,
                far: false,
                last_at: 0.0,
                shot_at: None,
            })
        });
        // the guide voice starts off (the singer's part is yours); the next songs keep it where it's put
        if BEFORE.with_borrow(|b| b.vocals.is_none()) {
            let was = self.part_gains.borrow().get("vocals").copied().unwrap_or(1.0);
            BEFORE.with_borrow_mut(|b| b.vocals = Some(was));
            v.guide.set_value(0.0);
        }
        self.part_gains.borrow_mut().insert("vocals".into(), v.guide.value() / 100.0);
        self.apply_mix();
        transpose::set_transpose(0);
        v.semis_label.set_label("Transpose 0");
        v.key_label.set_label("Key: finding…");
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
                let here = NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.song.key() == song_key));
                if !here {
                    return;
                }
                match found {
                    Ok(data) => {
                        NOW.with(|n| {
                            if let Some(s) = n.borrow_mut().as_mut() {
                                s.scorer = Some(Scorer::new(data.guide.clone()));
                                s.data = Some(data);
                            }
                        });
                    }
                    Err(e) => crate::log::note(&format!("sing: no key or guide: {e}")),
                }
                me.show_key();
                me.start_mic();
            },
        );
    }

    /// The mic, as Microphone settings say (started off the window's thread: drivers take their time);
    /// its news comes to sing_frame. The song goes over to the same output.
    fn start_mic(self: &Rc<Self>) {
        let Some(key) = NOW.with_borrow_mut(|n| {
            let s = n.as_mut()?;
            s.mic = None; // the one before stops first: an interface's driver takes one at a time
            s.events = None;
            s.lost = false;
            s.far = false;
            s.howl = HowlState::Quiet;
            Some(s.song.key())
        }) else {
            return;
        };
        let mut s = self.settings.borrow().mic.clone();
        s.voice = self.voice_now();
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let events: mic::Events = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let tap: mic::Tap = Box::new(|x: &[f32]| {
            let peak = x.iter().fold(0f32, |a, v| a.max(v.abs()));
            LEVEL.store(peak.min(1.0).to_bits(), AtOrd::Relaxed);
        });
        let start = STARTS.get() + 1;
        STARTS.set(start);
        let me = Rc::downgrade(self);
        bg(
            move || {
                let out = mic::pick_output(&mic::outputs(), s.output.as_deref()).map(|d| d.id.clone());
                (out, Mic::start(s, events, Some(tap)))
            },
            move |(out, started)| {
                let Some(me) = me.upgrade() else { return };
                // Sing closed, another song, or a newer start meanwhile: this one stops again (dropped)
                if STARTS.get() != start || !NOW.with_borrow(|n| n.as_ref().is_some_and(|s| s.song.key() == key)) {
                    return;
                }
                me.song_to_output(out);
                match started {
                    Ok(m) => {
                        // what was changed while it started
                        m.set_voice(me.voice_now());
                        m.set_hear_myself(me.settings.borrow().mic.hear_myself);
                        NOW.with_borrow_mut(|n| {
                            if let Some(s) = n.as_mut() {
                                s.mic = Some(m);
                                s.events = Some(rx);
                            }
                        });
                        if let Some(v) = view() {
                            v.banner.set_title(""); // (a "no mic" from before is over)
                        }
                    }
                    Err(e) => {
                        crate::log::note(&format!("sing: the mic didn't start: {e}"));
                        if let Some(v) = view() {
                            v.banner.set_button_label(None);
                            v.banner.set_title(NO_MIC);
                            v.banner.set_revealed(true);
                        }
                    }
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
        if !NOW.with_borrow(|n| n.as_ref().is_some_and(|s| s.data.is_some() || s.mic.is_some())) {
            return;
        }
        if device {
            self.start_mic();
            return;
        }
        let hear = self.settings.borrow().mic.hear_myself;
        NOW.with_borrow_mut(|n| {
            if let Some(s) = n.as_mut() {
                if let Some(m) = &s.mic {
                    m.set_hear_myself(hear);
                }
                s.far = hear && mic::measured_delay_ms().is_some_and(|ms| ms > 20.0);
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
        s.scale = NOW.with(|n| {
            let n = n.borrow();
            let Some(ss) = n.as_ref() else { return Scale::Chromatic };
            match (&ss.data, ss.all_notes) {
                (Some(d), false) => Scale::Key(d.key.transposed(ss.semis)),
                _ => Scale::Chromatic,
            }
        });
        s
    }

    /// A voice control moved: the mic takes it now, Settings keep it.
    fn sing_voice_changed(&self) {
        let v = self.voice_now();
        NOW.with(|n| {
            if let Some(m) = n.borrow().as_ref().and_then(|s| s.mic.as_ref()) {
                m.set_voice(v);
            }
        });
        let mut s = self.settings.borrow_mut();
        s.mic.voice = radiance_core::karaoke::voice::VoiceSettings { scale: Scale::Chromatic, ..v };
        settings::save(&s);
    }

    fn show_key(&self) {
        let Some(v) = view() else { return };
        let text = NOW.with(|n| {
            let n = n.borrow();
            let ss = n.as_ref()?;
            Some(match (&ss.data, ss.all_notes) {
                (_, true) => "Key: All Notes".to_string(),
                (Some(d), _) => format!("Key: {}", d.key.transposed(ss.semis)),
                (None, _) => "Key: All Notes".to_string(),
            })
        });
        v.key_label.set_label(&text.unwrap_or_else(|| "Key".into()));
    }

    /// The key picker: the singer's own key for this song (kept), or all notes.
    fn key_chosen(&self, key: Option<Key>) {
        NOW.with(|n| {
            if let Some(ss) = n.borrow_mut().as_mut() {
                match key {
                    Some(k) => {
                        // what's picked is heard as sung: the song's own key is that, transposed back
                        let own = k.transposed(-ss.semis);
                        crate::db::set_sing_key(&ss.song.key(), own.root, own.minor, true);
                        if let Some(d) = ss.data.as_mut() {
                            d.key = own;
                            d.fixed = true;
                        } else {
                            ss.data = Some(SongForSing { key: own, fixed: true, guide: Vec::new() });
                        }
                        ss.all_notes = false;
                    }
                    None => ss.all_notes = true,
                }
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
        let semis = NOW.with(|n| {
            let mut n = n.borrow_mut();
            let ss = n.as_mut()?;
            ss.semis = (ss.semis + d).clamp(-6, 6);
            Some(ss.semis)
        });
        let Some(semis) = semis else { return };
        transpose::set_transpose(semis);
        if let Some(v) = view() {
            v.semis_label.set_label(&format!("Transpose {}{semis}", if semis > 0 { "+" } else { "" }));
        }
        self.show_key();
        self.sing_voice_changed();
    }

    fn record_toggled(&self, on: bool) {
        let song = NOW.with(|n| n.borrow().as_ref().map(|s| s.song.clone()));
        let Some(song) = song else {
            if let (true, Some(v)) = (on, view()) {
                v.record.set_active(false); // nothing is being sung
            }
            return;
        };
        if on {
            match record::start_recording(&song) {
                Ok(p) => NOW.with(|n| {
                    if let Some(s) = n.borrow_mut().as_mut() {
                        s.recording = Some(p);
                    }
                }),
                Err(e) => {
                    self.toast(&format!("Recording couldn't start: {e}"));
                    if let Some(v) = view() {
                        v.record.set_active(false);
                    }
                }
            }
        } else {
            let (key, score) = NOW.with(|n| n.borrow_mut().as_mut().map(|s| { s.recording = None; (s.song.key(), s.scorer.as_ref().map(|x| x.total()).unwrap_or(0)) })).unwrap_or_default();
            self.finish_recording(key, score);
        }
    }

    /// The recording kept, with the song's score so far.
    fn finish_recording(&self, key: String, score: u8) {
        let Some(path) = record::stop_recording() else { return };
        crate::db::add_sing_recording(&crate::db::SingRecording { file: path.display().to_string(), key, at: glib::DateTime::now_utc().map(|d| d.to_unix()).unwrap_or(0), score });
        self.toast(&format!("Recording kept: {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()));
    }

    /// Splits the song for Sing (the fast split), then Sing starts by itself.
    fn split_for_sing(self: &Rc<Self>) {
        let Some(t) = NOW.with(|n| n.borrow().as_ref().map(|s| s.song.clone())).or_else(|| self.current.borrow().clone()) else { return };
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
                me.begin_sing(&t);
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
        let Some(mut s) = NOW.with(|n| n.borrow_mut().take()) else { return };
        let total = s.scorer.as_ref().map(|x| x.total()).unwrap_or(0);
        if s.recording.take().is_some() {
            self.finish_recording(s.song.key(), total);
            if let Some(v) = view() {
                v.record.set_active(false); // (its handler finds no session: nothing more)
            }
        }
        s.mic.take(); // the mic stops
        LEVEL.store(0, AtOrd::Relaxed);
        transpose::set_transpose(0);
        if let Some(v) = view() {
            v.banner.set_revealed(false);
        }
        if s.sang && s.shot_at.is_none() && s.data.as_ref().is_some_and(|d| sung_through(&d.guide, s.last_at)) {
            self.score_card(&s.song, total);
        }
    }

    /// The song's score, and its best.
    fn score_card(&self, song: &Track, total: u8) {
        let new_best = crate::db::sing_scored(&song.key(), total);
        let best = crate::db::sing_best(&song.key()).unwrap_or(total);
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
            if over && NOW.with_borrow(|n| n.as_ref().is_some_and(|s| s.last_at > 0.0)) {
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
                self.begin_sing(&t);
            }
            return;
        }
        // the song moved on to another, or started over (repeat): its score, then Sing for the one playing
        let changed = NOW.with(|n| n.borrow().as_ref().is_some_and(|s| s.shot_at.is_none() && (self.current.borrow().as_ref().is_some_and(|c| c.key() != s.song.key()) || (at < 5.0 && s.data.as_ref().is_some_and(|d| sung_through(&d.guide, s.last_at))))));
        if changed {
            self.stop_session();
            if let Some(t) = self.current.borrow().clone() {
                self.begin_sing(&t);
            }
            return;
        }
        let delay = (mic::measured_delay_ms().unwrap_or(0.0) as f64 + self.settings.borrow().mic.nudge_ms as f64) / 1000.0;
        let hear = self.settings.borrow().mic.hear_myself;
        NOW.with(|n| {
            let mut n = n.borrow_mut();
            let Some(s) = n.as_mut() else { return };
            s.last_at = at;
            // the lyrics can come after Sing opens
            let theirs = self.lyric_lines.borrow();
            let same = s.lines.len() == theirs.len() && s.lines.first().map(|l| &l.line.text) == theirs.first().map(|l| &l.line.text);
            if s.shot_at.is_none() && !same {
                s.lines = theirs.iter().map(|l| SungLine { line: l.line.clone(), head: l.head.clone(), spans: l.spans.clone() }).collect();
            }
            let news: Vec<SingEvent> = s.events.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
            for e in news {
                match e {
                    SingEvent::Pitch(m) => {
                        let t = at - delay;
                        s.sung.push_back((t, m));
                        s.sang |= m.is_some();
                        if let Some(sc) = s.scorer.as_mut() {
                            sc.feed(t, m.map(|m| m - s.semis as f32));
                        }
                    }
                    SingEvent::Howl(h) => s.howl = h,
                    SingEvent::MicLost => s.lost = true,
                    SingEvent::MicBack => s.lost = false,
                    SingEvent::Delay(ms) => s.far = hear && ms > 20.0,
                }
            }
            while s.sung.front().is_some_and(|(t, _)| *t < at - LANE_BEFORE - 1.0 || *t > at + 1.0) {
                s.sung.pop_front();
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
            // the banner: feedback first, then a lost mic, then a late output
            let say = match (s.howl, s.lost, s.far) {
                (HowlState::Notching { .. } | HowlState::Ducking, _, _) => Some(HOWL),
                (_, true, _) => Some(MIC_LOST),
                (_, _, true) => Some(FAR),
                _ => None,
            };
            match say {
                Some(t) => {
                    v.banner.set_button_label((t == FAR).then_some(USE_MONITOR));
                    v.banner.set_title(t);
                    v.banner.set_revealed(true);
                }
                None if v.banner.title() != NO_MIC => v.banner.set_revealed(false),
                None => {}
            }
        });
        let level = f32::from_bits(LEVEL.load(AtOrd::Relaxed));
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
            n.as_ref().map(|s| {
                let sung = s.sung.iter().filter(|(_, m)| m.is_some()).count();
                format!("mic {}, key {:?}, {} guide notes, {} of {} pitches sung, score {:?}, {} semitones, howl {:?}, lost {}, late {}, {} lines", s.mic.is_some(), s.data.as_ref().map(|d| d.key.to_string()), s.data.as_ref().map(|d| d.guide.len()).unwrap_or(0), sung, s.sung.len(), s.scorer.as_ref().map(|x| x.total()), s.semis, s.howl, s.lost, s.far, s.lines.len())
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
        let line = |s: f64, e: f64, text: &str| {
            let words: Vec<lyrics::Word> = text.split(' ').enumerate().map(|(i, w)| lyrics::Word { start: s + i as f64 * 0.45, end: s + i as f64 * 0.45 + 0.4, text: w.into() }).collect();
            lyrics::Line { start: s, end: e, text: text.into(), words, singer: None }
        };
        let lines = radiance_core::sing::prepare(vec![line(10.0, 13.5, "Sa ilalim ng mga bituin"), line(13.6, 17.0, "Ikaw ang aking hiling"), line(17.2, 20.5, "Kahit malayo ka man")]);
        let guide = vec![GuideNote { start: 10.0, end: 10.9, midi: 64.0 }, GuideNote { start: 11.0, end: 11.8, midi: 67.0 }, GuideNote { start: 11.9, end: 13.3, midi: 69.0 }, GuideNote { start: 13.6, end: 14.6, midi: 67.0 }, GuideNote { start: 14.7, end: 16.8, midi: 64.0 }];
        let at = 12.2;
        let mut sung = VecDeque::new();
        let mut x = 9.5;
        while x <= at {
            let g = guide.iter().find(|n| x >= n.start && x < n.end).map(|n| n.midi + 0.25 * (x as f32 * 11.0).sin());
            sung.push_back((x, g));
            x += 0.02;
        }
        let mut scorer = Scorer::new(guide.clone());
        for (t, m) in &sung {
            scorer.feed(*t, *m);
        }
        let key = Key { root: 9, minor: true };
        NOW.with(|n| {
            *n.borrow_mut() = Some(Session {
                song: t.clone(),
                mic: None,
                events: None,
                data: Some(SongForSing { key, fixed: false, guide }),
                lines,
                scorer: Some(scorer),
                sung,
                semis: 0,
                all_notes: false,
                sang: true,
                recording: None,
                howl: if state == "howl" { HowlState::Notching { hz: 1000.0 } } else { HowlState::Quiet },
                lost: state == "lost",
                far: false,
                last_at: at,
                shot_at: Some(at),
            })
        });
        LEVEL.store(0.55f32.to_bits(), AtOrd::Relaxed);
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

/// `m` in the octave nearest `near` (an octave apart is the same note to a singer).
fn folded(m: f32, near: f32) -> f32 {
    m + 12.0 * ((near - m) / 12.0).round()
}

/// The song was sung to its end: `at` is past (or within 2 s of) its last sung note.
fn sung_through(guide: &[GuideNote], at: f64) -> bool {
    guide.last().is_some_and(|n| at >= n.end - 2.0)
}

/// The pitch lane: the guide's notes as rounded bars, your voice as a line, the moment now as a soft line.
/// With reduced motion the lane turns a page every few seconds instead of sliding.
fn draw_lane(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: i32, h: i32) {
    let (w, h) = (w as f64, h as f64);
    NOW.with(|n| {
        let n = n.borrow();
        let Some(s) = n.as_ref() else { return };
        let calm = !area.settings().is_gtk_enable_animations();
        let span = LANE_BEFORE + LANE_AFTER;
        let from = if calm { (s.last_at / span).floor() * span } else { s.last_at - LANE_BEFORE };
        let x_of = |t: f64| (t - from) / span * w;
        let shift = s.semis as f32;
        let guide: Vec<GuideNote> = s.data.as_ref().map(|d| d.guide.iter().filter(|g| g.end > from && g.start < from + span).copied().collect()).unwrap_or_default();
        // the notes shown: the guide's, at least an octave
        let (mut lo, mut hi) = guide.iter().fold((f32::MAX, f32::MIN), |(lo, hi), g| (lo.min(g.midi + shift), hi.max(g.midi + shift)));
        if lo > hi {
            (lo, hi) = (55.0, 72.0);
        }
        let mid = (lo + hi) / 2.0;
        let range = (hi - lo).max(12.0) + 4.0;
        let (lo, hi) = (mid - range / 2.0, mid + range / 2.0);
        let y_of = |m: f32| h - ((m - lo) / (hi - lo)) as f64 * h;
        let fg = area.color();
        // the guide's notes
        for g in &guide {
            let (x0, x1) = (x_of(g.start).max(0.0), x_of(g.end).min(w));
            let y = y_of(g.midi + shift);
            rounded(cr, x0, y - 6.0, (x1 - x0).max(4.0), 12.0, 6.0);
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.22);
            let _ = cr.fill();
        }
        // your voice: folded to the octave of the guide note it's under (an octave apart is right too)
        cr.set_source_rgba(0.965, 0.769, 0.325, 0.95);
        cr.set_line_width(4.0);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        let mut drawing = false;
        for (t, m) in &s.sung {
            let (Some(m), true) = (m, *t >= from && *t <= from + span) else {
                drawing = false;
                continue;
            };
            let near = guide.iter().find(|g| *t >= g.start && *t < g.end).map(|g| g.midi + shift).unwrap_or(mid);
            let (x, y) = (x_of(*t), y_of(folded(*m, near)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_octave_apart_is_drawn_on_the_same_note() {
        assert_eq!(folded(48.0, 60.0), 60.0);
        assert_eq!(folded(73.0, 60.0), 61.0);
        assert_eq!(folded(59.5, 60.0), 59.5);
    }

    #[test]
    fn a_score_is_for_a_song_sung_to_its_end() {
        let guide = [GuideNote { start: 10.0, end: 12.0, midi: 60.0 }, GuideNote { start: 100.0, end: 104.0, midi: 62.0 }];
        assert!(!sung_through(&guide, 50.0));
        assert!(sung_through(&guide, 103.0));
        assert!(!sung_through(&[], 103.0));
    }
}
