//! Karaoke Recordings (the menu): what you recorded in Sing, newest first: play it, show it in its
//! folder, or delete it (to the Trash).

use super::*;

impl Ui {
    pub(super) fn karaoke_recordings_dialog(self: &Rc<Self>) {
        let page = adw::PreferencesPage::new();
        let dialog = adw::PreferencesDialog::builder().title("Karaoke Recordings").content_width(620).content_height(560).build();
        dialog.add(&page);
        self.fill_recordings(&page);
        dialog.present(Some(&self.window));
    }

    fn fill_recordings(self: &Rc<Self>, page: &adw::PreferencesPage) {
        let recordings = if std::env::var_os("RADIANCE_SHOT_RECORDINGS_SAMPLE").is_some() { shot_recordings() } else { crate::db::sing_recordings() };
        let group = adw::PreferencesGroup::builder().title("Your Recordings").description("Kept in Music › Radiance Music › Karaoke, as FLAC: your voice with the song.").build();
        page.add(&group);
        if recordings.is_empty() {
            let empty = adw::ActionRow::builder().title("No recordings yet").subtitle("In Sing, tap Record: your voice and the song are kept here.").build();
            empty.add_prefix(&gtk::Image::from_icon_name("media-record-symbolic"));
            group.add(&empty);
            return;
        }
        for r in recordings {
            let file = std::path::PathBuf::from(&r.file);
            let name = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let when = glib::DateTime::from_unix_local(r.at).ok().and_then(|d| d.format("%b %-d, %Y %-I:%M %p").ok()).map(|s| s.to_string()).unwrap_or_default();
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&name).as_str()).subtitle(format!("Score {} · {when}", r.score)).build();
            row.add_prefix(&gtk::Image::from_icon_name("audio-x-generic-symbolic"));
            let mk = |icon: &str, tip: &str| gtk::Button::builder().icon_name(icon).tooltip_text(tip).valign(gtk::Align::Center).css_classes(["flat", "circular"]).build();
            let (play, folder, delete) = (mk("media-playback-start-symbolic", "Play it"), mk("folder-open-symbolic", "Show it in its folder"), mk("user-trash-symbolic", "Delete it (to the Trash)"));
            for b in [&play, &folder, &delete] {
                row.add_suffix(b);
            }
            let me = Rc::downgrade(self);
            let f = file.clone();
            play.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    gtk::FileLauncher::new(Some(&gio::File::for_path(&f))).launch(Some(&me.window), gio::Cancellable::NONE, |_| {});
                }
            });
            let me = Rc::downgrade(self);
            let f = file.clone();
            folder.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    gtk::FileLauncher::new(Some(&gio::File::for_path(&f))).open_containing_folder(Some(&me.window), gio::Cancellable::NONE, |_| {});
                }
            });
            let me = Rc::downgrade(self);
            let (f, row_weak, group_weak) = (file.clone(), row.downgrade(), group.downgrade());
            delete.connect_clicked(move |_| {
                let Some(me) = me.upgrade() else { return };
                let ask = adw::AlertDialog::new(Some("Delete this recording?"), Some("It goes to the Trash: you can still bring it back from there."));
                ask.add_response("cancel", "Cancel");
                ask.add_response("delete", "Delete");
                ask.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
                ask.set_close_response("cancel");
                let (f, me2, row_weak, group_weak) = (f.clone(), Rc::downgrade(&me), row_weak.clone(), group_weak.clone());
                ask.connect_response(None, move |_, r| {
                    if r != "delete" {
                        return;
                    }
                    let Some(me) = me2.upgrade() else { return };
                    match gio::File::for_path(&f).trash(gio::Cancellable::NONE) {
                        Ok(()) => {
                            crate::db::forget_sing_recording(&f.display().to_string());
                            if let (Some(row), Some(group)) = (row_weak.upgrade(), group_weak.upgrade()) {
                                group.remove(&row);
                            }
                            me.toast("Recording moved to the Trash");
                        }
                        Err(e) => me.toast(&format!("It couldn't be deleted: {e}")),
                    }
                });
                ask.present(Some(&me.window));
            });
            group.add(&row);
        }
    }
}

/// Screenshots: two made-up rows (no recordings on the build server).
fn shot_recordings() -> Vec<crate::db::SingRecording> {
    let r = |name: &str, at: i64, score: u8| crate::db::SingRecording { file: format!("/music/Karaoke/{name}.flac"), key: "shot".into(), at, score };
    vec![r("Ana Reyes - Bituin sa Gabi 2026-12-17 21.40", 1_797_515_000, 87), r("Ben Cruz - Tag-ulan 2026-12-16 20.05", 1_797_422_700, 72)]
}
