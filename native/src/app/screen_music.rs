//! Music of the title screen, the galleries and the selection screen, and the
//! current music.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MusicScreenKind {
    Title,
    SceneGallery,
    PictureGallery,
    MusicGallery,
    Selection,
    Map,
}

impl From<GalleryKind> for MusicScreenKind {
    fn from(kind: GalleryKind) -> Self {
        match kind {
            GalleryKind::Cg => Self::PictureGallery,
            GalleryKind::Scene => Self::SceneGallery,
        }
    }
}

impl InteractiveApp {
    /// A screen has appeared: change to its music, without a fade and without
    /// restarting a track that already plays. The title screen, the scene
    /// gallery and the selection screen also stop voice and effects.
    pub(super) fn enter_screen_music(&mut self, screen: MusicScreenKind) {
        self.process_audio_events();
        self.music_scene_bgm = None;
        if matches!(
            screen,
            MusicScreenKind::Title
                | MusicScreenKind::SceneGallery
                | MusicScreenKind::Selection
                | MusicScreenKind::Map
        ) {
            if let Some(player) = self.audio_player.as_mut() {
                player.stop_voice_bank();
                player.stop_se_banks();
                player.clear_last_voice_replay();
            }
            self.runtime.vm.audio_state = crate::vm::AudioState {
                bgm: self.runtime.vm.audio_state.bgm.take(),
                muted_bgm: self.runtime.vm.audio_state.muted_bgm.take(),
                ..Default::default()
            };
            self.runtime.last_voice_event = None;
        }
        if screen == MusicScreenKind::MusicGallery {
            self.stop_screen_music();
        } else if !self.play_screen_track(screen)
            && !self.screen_music_playing
            && !matches!(screen, MusicScreenKind::Selection | MusicScreenKind::Map)
        {
            // Without a track the music goes on, unless a scene left it.
            self.stop_screen_music();
        }
        self.drain_audio_diagnostics();
        self.audio_event_cursor = self.runtime.vm.events.len();
    }

    pub(super) fn stop_screen_music(&mut self) {
        if let Some(player) = self.audio_player.as_mut() {
            player.stop_bgm_channel();
        }
        self.runtime.vm.audio_state.bgm = None;
        self.runtime.vm.audio_state.muted_bgm = None;
        self.runtime.vm.current_music = None;
        self.screen_music_playing = false;
    }

    /// The title data's sound name for a screen, with its diagnostic names.
    fn screen_track_reference(
        &mut self,
        screen: MusicScreenKind,
    ) -> (Option<String>, &'static str, &'static str) {
        let ui = self.ui_pack.as_ref();
        match screen {
            MusicScreenKind::Title => (
                self.title_pack
                    .as_ref()
                    .and_then(|pack| pack.title.bgm_ref.clone()),
                "title.bgm_ref",
                "title.bgm_unresolved",
            ),
            MusicScreenKind::Selection => {
                let time = self
                    .selection_screen
                    .as_ref()
                    .and_then(|screen| self.runtime.vm.vars.get(screen.roles.time.into()).ok())
                    .and_then(|time| usize::try_from(time).ok())
                    // The five-card layout draws clocks for 0 and 1 only.
                    .filter(|time| {
                        let five_card = self.selection_screen.as_ref().is_some_and(|screen| {
                            screen.layout == crate::selection::SelectionLayoutKind::FiveCard
                        });
                        !five_card || *time < 2
                    })
                    .unwrap_or(0);
                let tracks = self
                    .selection_pack
                    .as_ref()
                    .map(|pack| &pack.bgm_ref)
                    .filter(|tracks| !tracks.is_empty());
                (
                    tracks
                        .and_then(|tracks| tracks.get(time).or_else(|| tracks.first()))
                        .cloned()
                        .flatten(),
                    "selection.bgm_ref",
                    "selection.bgm_unresolved",
                )
            }
            MusicScreenKind::Map => {
                let time = self
                    .map_screen
                    .as_ref()
                    .map(|screen| screen.time_value(&self.runtime.vm.vars))
                    .and_then(|time| usize::try_from(time).ok())
                    .unwrap_or(0);
                let tracks = ui
                    .and_then(|pack| pack.map.as_deref())
                    .map(|section| &section.bgm_ref)
                    .filter(|tracks| !tracks.is_empty());
                (
                    tracks
                        .and_then(|tracks| tracks.get(time).or_else(|| tracks.first()))
                        .cloned()
                        .flatten(),
                    "map.bgm_ref",
                    "map.bgm_unresolved",
                )
            }
            _ => (
                ui.and_then(|pack| pack.gallery.as_ref())
                    .and_then(|gallery| gallery.config.bgm_ref.clone()),
                "gallery.config.bgm_ref",
                "gallery.bgm_unresolved",
            ),
        }
    }

    /// Make the screen's track from the title data the current music. False if
    /// there is none.
    fn play_screen_track(&mut self, screen: MusicScreenKind) -> bool {
        let (reference, key, code) = self.screen_track_reference(screen);
        let Some(reference) = reference else {
            return false;
        };
        let mut diagnostics = Vec::new();
        let (_, asset) = crate::music::resolve_track_reference(
            self.runtime.game(),
            &reference,
            &mut diagnostics,
            key,
        );
        let source = match screen {
            MusicScreenKind::Title => "title",
            MusicScreenKind::Selection => "selection",
            MusicScreenKind::Map => "map",
            _ => "gallery",
        };
        let Some(file) = asset.map(|asset| asset.to_resolved_file("gallery")) else {
            self.runtime.vm.add_diagnostic(
                code,
                format!("{key} {reference:?} was not found"),
                "warning",
                Map::new(),
            );
            return false;
        };
        let name = file
            .resolved_name
            .clone()
            .unwrap_or_else(|| file.name.clone());
        let muted = !self.runtime.audio_settings.music_category_available();
        let slot = match self.audio_player.as_ref() {
            Some(player) => player.bgm_stored_filename(),
            None => self
                .runtime
                .vm
                .audio_state
                .bgm
                .as_ref()
                .and_then(|bgm| bgm.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string),
        };
        let same = slot.is_some_and(|slot| slot.eq_ignore_ascii_case(&name));
        if let Some(player) = self.audio_player.as_mut() {
            // While muted this only empties the slot.
            if !same && !player.play_bgm_resolved(&self.runtime.vm.game, &file, source) {
                return false;
            }
        }
        let entry = json!({"name": name, "filename": name});
        let audio = &mut self.runtime.vm.audio_state;
        (audio.bgm, audio.muted_bgm) = if muted && !same {
            (None, Some(entry))
        } else {
            (Some(entry), None)
        };
        self.runtime.vm.current_music = None;
        // The selection screen's track stays on in the story, as its music.
        self.screen_music_playing = !matches!(screen, MusicScreenKind::Selection | MusicScreenKind::Map);
        let mut data = Map::from_iter([("file".to_string(), json!(name))]);
        let event = match screen {
            MusicScreenKind::Title => "title_music",
            // Logged like the script's music instruction.
            MusicScreenKind::Selection | MusicScreenKind::Map => {
                let action = match (same, muted) {
                    (true, _) => "noop",
                    (false, true) => "suppressed",
                    (false, false) => "play",
                };
                data.insert("command".into(), json!("bgm"));
                data.insert("action".into(), json!(action));
                data.insert("bank".into(), json!("bgm"));
                data.insert("name".into(), json!(name));
                data.insert(
                    "source".into(),
                    json!(if screen == MusicScreenKind::Map {
                        "map_screen"
                    } else {
                        "selection_screen"
                    }),
                );
                "audio"
            }
            _ => "gallery_music",
        };
        self.runtime.vm.emit(event, data);
        true
    }

    /// Start the current music if the slot does not hold it, as after it was
    /// muted when it was named.
    pub(super) fn apply_current_music(&mut self) {
        self.process_audio_events();
        if !self.runtime.audio_settings.music_category_available() {
            return;
        }
        let audio = &mut self.runtime.vm.audio_state;
        if let Some(muted) = audio.muted_bgm.take() {
            audio.bgm = Some(muted);
        }
        let Some(mut data) = audio.bgm.as_ref().and_then(Value::as_object).cloned() else {
            return;
        };
        let Some(player) = self.audio_player.as_ref() else {
            return;
        };
        let name = ["resolved_name", "name"]
            .iter()
            .find_map(|key| data.get(*key).and_then(Value::as_str));
        let slot = player.bgm_stored_filename();
        if name
            .zip(slot)
            .is_some_and(|(name, slot)| slot.eq_ignore_ascii_case(name))
        {
            return;
        }
        // The volume is the present setting, not the one the entry started at.
        data.remove("volume");
        data.insert("command".into(), json!("bgm"));
        data.insert("action".into(), json!("play"));
        self.runtime.vm.emit("audio", data);
        self.process_audio_events();
    }

    /// Leave the music gallery for a menu. Over the title, the title appears.
    pub(super) fn abort_music_gallery_to_menu(&mut self, reason: &str) {
        let to_title = self.music_gallery_active && self.music_from_title;
        self.abort_music_gallery_for_transition(reason);
        if to_title {
            self.enter_screen_music(MusicScreenKind::Title);
        }
    }
}
