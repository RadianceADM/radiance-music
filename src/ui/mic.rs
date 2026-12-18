//! Microphone (the menu, and Sing's top): the mic's input and channel, the output, Hear Myself, the
//! measured delay, Line Up My Voice, and a 5-second test to hear yourself.

use std::sync::Arc;

use super::*;
use radiance_engine::karaoke::mic::{self, AudioDevice, Mic};

impl Ui {
    pub(super) fn microphone_dialog(self: &Rc<Self>) {
        let dialog = adw::PreferencesDialog::builder().title("Microphone").content_width(560).content_height(860).build();
        let page = adw::PreferencesPage::builder().icon_name("audio-input-microphone-symbolic").title("Microphone").build();
        dialog.add(&page);
        let (ins, outs) = if std::env::var_os("RADIANCE_SHOT").is_some() { shot_devices() } else { (mic::inputs(), mic::outputs()) };
        let s = self.settings.borrow().mic.clone();
        let (ins, outs) = (mic::with_chosen(ins, s.input.as_deref()), mic::with_chosen(outs, s.output.as_deref()));

        let input_group = adw::PreferencesGroup::builder().title("Your Mic").description("The interface or mic you sing into. The M-Audio AIR's own driver (ASIO) gives the shortest delay.").build();
        let input_names: Vec<String> = std::iter::once("Automatic".to_string()).chain(ins.iter().map(name_of)).collect();
        let input = adw::ComboRow::builder().title("Input").subtitle("Automatic: the M-Audio AIR when it's connected").model(&gtk::StringList::new(&input_names.iter().map(String::as_str).collect::<Vec<_>>())).build();
        input.add_prefix(&gtk::Image::from_icon_name("audio-input-microphone-symbolic"));
        input.set_selected(s.input.as_ref().and_then(|id| ins.iter().position(|d| &d.id == id)).map(|i| i as u32 + 1).unwrap_or(0));
        input_group.add(&input);
        let channels = s.input.as_ref().and_then(|id| ins.iter().find(|d| &d.id == id)).map(|d| d.channels).unwrap_or(2).max(1);
        let channel = adw::SpinRow::builder().title("Channel").subtitle("Which of the interface's inputs the mic is plugged into").adjustment(&gtk::Adjustment::new(s.channel as f64 + 1.0, 1.0, channels as f64, 1.0, 1.0, 0.0)).build();
        channel.add_prefix(&gtk::Image::from_icon_name("audio-card-symbolic"));
        input_group.add(&channel);
        page.add(&input_group);

        let out_group = adw::PreferencesGroup::builder().title("Where You Hear It").description("The song and your voice go out together here while you sing.").build();
        let out_names: Vec<String> = std::iter::once("Automatic".to_string()).chain(outs.iter().map(name_of)).collect();
        let output = adw::ComboRow::builder().title("Output").subtitle("Automatic: the M-Audio AIR when it's connected").model(&gtk::StringList::new(&out_names.iter().map(String::as_str).collect::<Vec<_>>())).build();
        output.add_prefix(&gtk::Image::from_icon_name("audio-speakers-symbolic"));
        output.set_selected(s.output.as_ref().and_then(|id| outs.iter().position(|d| &d.id == id)).map(|i| i as u32 + 1).unwrap_or(0));
        out_group.add(&output);
        let hear = adw::SwitchRow::builder().title("Hear Myself").subtitle("Your voice through the app, with auto-tune and reverb. Off: the interface's own Direct Monitor (no delay at all); auto-tune and reverb go into the recording only.").active(s.hear_myself).build();
        hear.add_prefix(&gtk::Image::from_icon_name("audio-headphones-symbolic"));
        out_group.add(&hear);
        let phones = adw::ComboRow::builder().title("Listening On").subtitle("On speakers, keep Hear Myself off").model(&gtk::StringList::new(&["Ask me", "Headphones", "Speakers"])).build();
        phones.add_prefix(&gtk::Image::from_icon_name("audio-headset-symbolic"));
        phones.set_selected(match s.headphones { None => 0, Some(true) => 1, Some(false) => 2 });
        out_group.add(&phones);
        page.add(&out_group);

        let delay_group = adw::PreferencesGroup::builder().title("Delay").build();
        let measured = mic::measured_delay_ms().map(|ms| format!("{ms:.0} ms, mic to ear{}", if ms > 20.0 { " (try the AIR's ASIO driver, or Hear Myself off)" } else { "" })).unwrap_or_else(|| "Measured when you sing or test".into());
        let delay = adw::ActionRow::builder().title("Measured Delay").subtitle(measured).build();
        delay.add_prefix(&gtk::Image::from_icon_name("preferences-system-time-symbolic"));
        delay_group.add(&delay);
        let nudge = adw::SpinRow::builder().title("Line Up My Voice").subtitle("Moves your voice earlier or later in recordings and the score (ms)").adjustment(&gtk::Adjustment::new(s.nudge_ms as f64, -100.0, 100.0, 5.0, 10.0, 0.0)).build();
        nudge.add_prefix(&gtk::Image::from_icon_name("object-flip-horizontal-symbolic"));
        delay_group.add(&nudge);
        let test = adw::ActionRow::builder().title("Test").subtitle("Hear yourself for 5 seconds, as Sing will sound").build();
        test.add_prefix(&gtk::Image::from_icon_name("audio-input-microphone-symbolic"));
        let test_button = gtk::Button::builder().valign(gtk::Align::Center).css_classes(["pill"]).build();
        let tb = gtk::Box::builder().spacing(6).build();
        tb.append(&gtk::Image::from_icon_name("media-playback-start-symbolic"));
        tb.append(&gtk::Label::new(Some("Test")));
        test_button.set_child(Some(&tb));
        test.add_suffix(&test_button);
        delay_group.add(&test);
        page.add(&delay_group);

        // every change kept at once
        let save = {
            let me = Rc::downgrade(self);
            let (ins, outs) = (ins.clone(), outs.clone());
            let (input, channel, output, hear, phones, nudge) = (input.clone(), channel.clone(), output.clone(), hear.clone(), phones.clone(), nudge.clone());
            Rc::new(move || {
                let Some(me) = me.upgrade() else { return };
                let mut st = me.settings.borrow_mut();
                let was = (st.mic.input.clone(), st.mic.channel, st.mic.output.clone());
                st.mic.input = (input.selected() > 0).then(|| ins.get(input.selected() as usize - 1).map(|d| d.id.clone())).flatten();
                st.mic.channel = (channel.value() as u8).saturating_sub(1);
                st.mic.output = (output.selected() > 0).then(|| outs.get(output.selected() as usize - 1).map(|d| d.id.clone())).flatten();
                st.mic.hear_myself = hear.is_active();
                st.mic.headphones = match phones.selected() { 1 => Some(true), 2 => Some(false), _ => None };
                st.mic.nudge_ms = nudge.value() as i32;
                settings::save(&st);
                let device = was != (st.mic.input.clone(), st.mic.channel, st.mic.output.clone());
                drop(st);
                me.sing_mic_changed(device); // Sing open behind it: at once
            })
        };
        let f = save.clone();
        input.connect_selected_notify(move |_| f());
        let f = save.clone();
        output.connect_selected_notify(move |_| f());
        let f = save.clone();
        phones.connect_selected_notify(move |_| f());
        let f = save.clone();
        hear.connect_active_notify(move |_| f());
        let f = save.clone();
        channel.connect_value_notify(move |_| f());
        let f = save.clone();
        nudge.connect_value_notify(move |_| f());
        let me = Rc::downgrade(self);
        let delay_row = delay.downgrade();
        test_button.connect_clicked(move |b| {
            let Some(me) = me.upgrade() else { return };
            me.test_mic(b, delay_row.clone());
        });
        dialog.present(Some(&self.window));
    }

    /// Five seconds of your own voice, as Sing would sound (not while Sing has the mic).
    fn test_mic(self: &Rc<Self>, b: &gtk::Button, delay: glib::WeakRef<adw::ActionRow>) {
        if self.stack.visible_child_name().as_deref() == Some("sing") {
            self.toast("Sing has the mic now: you hear yourself already");
            return;
        }
        let s = self.settings.borrow().mic.clone();
        let started = Mic::start(s, Arc::new(|_| {}), None);
        match started {
            Ok(m) => {
                b.set_sensitive(false);
                let (b, m) = (b.downgrade(), RefCell::new(Some(m)));
                glib::timeout_add_local_once(Duration::from_secs(5), move || {
                    m.borrow_mut().take();
                    if let Some(b) = b.upgrade() {
                        b.set_sensitive(true);
                    }
                    if let (Some(row), Some(ms)) = (delay.upgrade(), mic::measured_delay_ms()) {
                        row.set_subtitle(&format!("{ms:.0} ms, mic to ear"));
                    }
                });
            }
            Err(e) => self.toast(&format!("The mic didn't start: {e}")),
        }
    }
}

fn name_of(d: &AudioDevice) -> String {
    if d.asio { format!("{} (ASIO)", d.name) } else { d.name.clone() }
}

/// Screenshots: the owner's interface as it would show (no devices on the build server).
fn shot_devices() -> (Vec<AudioDevice>, Vec<AudioDevice>) {
    let air = |asio: bool| AudioDevice { id: format!("{}:M-Audio AIR 192 4", if asio { "asio" } else { "wasapi" }), name: "M-Audio AIR 192 4".into(), asio, channels: 2 };
    let speakers = AudioDevice { id: "wasapi:Speakers (Realtek)".into(), name: "Speakers (Realtek)".into(), asio: false, channels: 2 };
    (vec![air(true), air(false)], vec![air(true), air(false), speakers])
}
