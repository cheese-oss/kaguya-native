use std::panic::{AssertUnwindSafe, catch_unwind};

use super::messages::panic_text;
use super::*;

impl InteractiveApp {
    pub fn render_frame(&mut self) -> Result<(FrameBuffer, Vec<Diagnostic>), String> {
        self.last_menu_hits.clear();
        if let Some(frame) = self.replay_fade_out_frame() {
            self.last_command_strip_hits.clear();
            return Ok((frame, Vec::new()));
        }
        self.load_read_choices();
        self.update_current_line_read_status();
        if let Some(player) = self.audio_player.as_ref() {
            self.runtime.audio_driven = true;
            self.runtime.voice_playing = player.voice_bank_playing();
        }
        // The gauge popup shows no message window.
        let overlay = self.options.overlay && self.page_popup.is_none();
        self.runtime.reveal_glyphs = self.reveal_glyphs.filter(|_| self.waiting_text);
        self.runtime.picture_pointer = self.picture_pointer_state();
        self.runtime.vm.game.begin_frame();
        let result = self.runtime.render_frame_with_renderer(
            overlay,
            Some(&mut self.last_menu_hits),
            self.text_renderer.as_mut(),
        );
        // A box must show even over a scene that can no longer be drawn.
        let result = match result {
            Err(_) if self.message_box.is_some() => {
                let (width, height) = self.game_resolution();
                FrameBuffer::new_with_clear(width, height, [0, 0, 0, 255])
                    .map(|frame| (frame, Vec::new()))
            }
            result => result,
        };
        self.runtime.reveal_glyphs = None;
        self.runtime.picture_pointer = None;
        let (mut frame, diagnostics) = result.map_err(|e| e.to_string())?;
        self.note_frame_problems(&diagnostics);
        self.last_render_diagnostics = diagnostics.clone();
        self.last_frame_size = (frame.width, frame.height);
        self.last_pause_hits.clear();
        self.last_system_hits.clear();
        self.last_save_load_hits.clear();
        self.last_controller_hits.clear();
        self.last_selection_hits.clear();
        self.last_map_hits.clear();
        self.last_music_hits.clear();
        self.last_title_hits.clear();
        self.last_command_strip_hits.clear();
        self.last_transparency_hits.clear();
        self.last_likability_hits.clear();
        self.last_likability_text_regions.clear();
        self.last_title_return_hits.clear();
        self.last_name_dialog_hits.clear();
        self.last_gallery_hits.clear();
        if self.map_black_hold && self.map_screen.is_none() {
            frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 255]);
            // The next effect starts from what is shown, not from the scene
            // composed underneath.
            self.runtime.last_rendered_frame = Some(frame.clone());
        }
        if self.title_menu_active && !self.controller_screen_active && !self.pause_active {
            // The title stays visible under the name dialog.
            let hits = self.draw_title_overlay(&mut frame);
            if self.name_dialog.is_some() {
                self.last_name_dialog_hits = self.draw_name_dialog_overlay(&mut frame);
                self.last_title_hits.clear();
            } else {
                self.last_title_hits = hits;
            }
        }
        if self.gallery_active
            && !self.controller_screen_active
            && !self.pause_active
            && !self.music_mode_active
            && !self.system_active
        {
            let hits = self.draw_gallery_overlay(&mut frame);
            self.last_gallery_hits = hits;
            if self.gallery_view.detail.is_some() || self.gallery_active {
                self.last_title_hits.clear();
            }
        }
        if self.selection_screen.is_some() {
            let hits = self.draw_selection_overlay(&mut frame);
            self.last_selection_hits = hits;
        }
        if self.map_screen.is_some() {
            let hits = self.draw_map_overlay(&mut frame);
            self.last_map_hits = hits;
        }
        if let Some(popup) = self.page_popup.as_ref() {
            popup.draw(&mut frame);
        }
        if self.controller_screen_active {
            let hits = self.draw_controller_overlay(&mut frame);
            self.last_controller_hits = hits;
        } else if self.music_mode_active {
            let hits = self.draw_music_overlay(&mut frame);
            self.last_music_hits = hits;
        } else if self.system_active {
            let hits = self.draw_system_overlay(&mut frame);
            self.last_system_hits = hits;
        } else if self.pause_active {
            let hits = self.draw_pause_overlay(&mut frame);
            self.last_pause_hits = hits;
        }
        if self.transparency_popup_active {
            let hits = self.draw_transparency_popup_overlay(&mut frame);
            self.last_transparency_hits = hits;
        }
        if self.likability_active {
            let hits = self.draw_likability_overlay(&mut frame);
            self.last_likability_hits = hits;
        }
        if self.title_return_confirm_active {
            let hits = self.draw_title_return_confirm_overlay(&mut frame);
            self.last_title_return_hits = hits;
        }
        if self.command_strip_visible() {
            let hits = self.current_command_strip_regions();
            self.draw_command_strip_overlay(&mut frame, &hits);
            self.last_command_strip_hits = hits;
        } else {
            self.last_command_strip_hits.clear();
        }
        if let Some(renderer) = self.text_renderer.as_mut() {
            let missing = renderer.take_missing_glyph_reports();
            if !missing.is_empty() {
                self.runtime
                    .vm
                    .diagnostics
                    .extend(crate::text::missing_glyph_diagnostics(&missing));
            }
        }
        let covering = self.system_active
            || self.title_return_confirm_active
            || self.message_box.is_some();
        if !covering {
            self.covered_frame = None;
        } else if self.covered_frame.is_none() {
            self.covered_frame = Some(self.last_frame.take());
        }
        self.last_frame = Some(FrameBuffer {
            width: frame.width,
            height: frame.height,
            rgba: frame.rgba.clone(),
        });
        self.quick_state.priority_frame = false;
        self.quick_state.click_frame_action = None;
        self.quick_state.click_event_checkpoint = None;
        self.quick_state.click_queued_snapshot = None;
        // After the copy above, so a later fade starts from the plain picture.
        self.draw_replay_transition(&mut frame);
        self.draw_title_start_wipe(&mut frame);
        if self.message_box.is_some() {
            self.draw_message_box(&mut frame);
            // Its OK button is what a click on these screens now hits.
            if let Some(ok) = self.message_ok_rect() {
                let hit = MenuHitRegion {
                    index: 0,
                    label: "OK".into(),
                    rect: ok,
                };
                if self.message_covers_save_load_error() {
                    self.last_system_hits = vec![hit.clone()];
                    self.last_save_load_hits = vec![MenuHitRegion {
                        index: crate::save_load::SAVE_LOAD_HIT_DIALOG_OK,
                        ..hit
                    }];
                }
            }
        }
        Ok((frame, diagnostics))
    }

    /// The screen as last shown without a menu or prompt over it, for save
    /// thumbnails.
    pub(super) fn uncovered_frame(&self) -> Option<&FrameBuffer> {
        match &self.covered_frame {
            Some(covered) => covered.as_ref(),
            None => self.last_frame.as_ref(),
        }
    }

    fn query_output_size(&mut self) -> (i32, i32) {
        let queried = self.sdl.get_surface_size();
        if queried.0 > 0 && queried.1 > 0 {
            if let (Some(event_size), Some(pre)) = (self.resize_event_size, self.pre_resize_output)
            {
                if queried == pre && event_size != queried {
                    self.output_size = event_size;
                } else {
                    self.output_size = queried;
                    if Some(queried) != self.pre_resize_output {
                        self.resize_event_size = None;
                        self.pre_resize_output = None;
                    }
                }
            } else {
                self.output_size = queried;
            }
        } else if self.output_size.0 <= 0 || self.output_size.1 <= 0 {
            self.output_size = self.window_size;
        }
        self.output_size
    }

    /// Draw, turning a drawing failure into a message; `None` once the
    /// program cannot go on.
    fn render_or_report(&mut self) -> Option<FrameBuffer> {
        let failure = match catch_unwind(AssertUnwindSafe(|| self.render_frame())) {
            Ok(Ok((frame, _))) => return Some(frame),
            Ok(Err(exc)) => exc,
            Err(payload) => panic_text(payload.as_ref()),
        };
        if self.title_menu_active || self.message_box.is_some() {
            // Not even the title screen can be shown.
            self.fail_startup(&failure);
            return None;
        }
        self.report_internal_error(&failure);
        let (width, height) = self.game_resolution();
        let mut frame = FrameBuffer::new_with_clear(width, height, [0, 0, 0, 255]).ok()?;
        self.last_frame_size = (width, height);
        self.draw_message_box(&mut frame);
        Some(frame)
    }

    pub fn present_frame(&mut self) -> Result<FrameBuffer, String> {
        let (frame, _) = self.render_frame()?;
        self.present(frame)
    }

    fn present(&mut self, frame: FrameBuffer) -> Result<FrameBuffer, String> {
        let frame_w = frame.width;
        let frame_h = frame.height;
        if self.sdl.texture_size() != (frame_w, frame_h) {
            self.sdl.destroy_texture();
            let _ = self.sdl.create_streaming_texture(frame_w, frame_h);
        }
        let (output_w, output_h) = self.query_output_size();
        let dst = letterbox_rect(frame_w, frame_h, output_w, output_h);
        self.sdl
            .update_texture(&frame.rgba, frame_w * 4)
            .map_err(|e| e.to_string())?;
        self.sdl
            .render_clear([0, 0, 0, 255])
            .map_err(|e| e.to_string())?;
        self.sdl
            .render_copy((dst.0 as f32, dst.1 as f32, dst.2 as f32, dst.3 as f32))
            .map_err(|e| e.to_string())?;
        self.sdl.render_present().map_err(|e| e.to_string())?;
        self.last_present_rect = Some(dst);
        self.present_frames += 1;
        Ok(frame)
    }

    fn save_state_if_requested(&mut self) {
        let Some(path) = self.options.state_save.clone() else {
            return;
        };
        // The script is already past the call, so the increase is applied.
        self.finish_page_popup();
        match self.runtime.save_state(&path) {
            Ok(()) => self.log(format!("state saved: {path}")),
            Err(exc) => {
                if self.error.is_none() {
                    self.error = Some(format!("failed to save state: {exc}"));
                }
                self.log(format!("state save failed: {exc}"));
            }
        }
    }

    pub(super) fn now(&mut self) -> f64 {
        (self.clock)()
    }

    fn sleep_seconds(&mut self, seconds: f64) {
        (self.sleep_fn)(seconds);
    }

    pub fn run(&mut self) -> PlayResult {
        let script_name = self.runtime.vm.script_name.clone();
        let script_index = self.runtime.vm.script_index;
        let mode = self.runtime.startup_mode.clone();
        self.log(format!(
            "starting interactive runtime script={script_name:?} script_index={script_index:?} mode={mode:?}"
        ));
        let start_clock = self.now();
        let mut next_frame = start_clock;
        let frame_interval = 1.0 / self.options.fps;
        self.setup_display();
        while !self.is_finished() {
            let events = self.sdl.poll_events();
            for event in events {
                self.handle_event(&event);
                if self.is_finished() {
                    break;
                }
            }
            if self.is_finished() {
                break;
            }
            let now = self.now();
            // Pump before frame gating/sleep so audio stays fed independently
            // of slow software rendering.
            let _ = self.update_audio_paced(now);
            if now + 1e-9 >= next_frame {
                self.logic_tick();
                let after_logic = self.now();
                let _ = self.update_audio_paced(after_logic);
                let Some(frame) = self.render_or_report() else {
                    break;
                };
                if let Err(exc) = self.present(frame) {
                    self.fail_with_system_box(MessageId::Display, "app.display_error", &exc);
                    break;
                }
                self.frames += 1;
                if self.is_finished() {
                    break;
                }
                if let Some(max_frames) = self.options.max_frames {
                    if self.frames as u64 >= max_frames {
                        self.log(format!("frame budget reached: {}", self.frames));
                        self.finish("frame_limit");
                        break;
                    }
                }
                next_frame += frame_interval;
                if next_frame < now - frame_interval * 4.0 {
                    next_frame = now + frame_interval;
                }
                continue;
            }
            let wait = (next_frame - now).clamp(0.0, 0.005);
            self.sleep_seconds(wait);
            let after_sleep = self.now();
            let _ = self.update_audio_paced(after_sleep);
        }
        let elapsed = (self.now() - start_clock).max(0.0);
        self.elapsed = elapsed;
        self.save_state_if_requested();
        if self.close_backend {
            self.close();
        }
        let average_fps = if elapsed > 0.0 {
            self.frames as f64 / elapsed
        } else {
            0.0
        };
        self.log(format!(
            "finished reason={} frames={} steps={} ticks={} elapsed={:.3}s avg_fps={:.2}",
            self.finish_reason.as_deref().unwrap_or("completed"),
            self.frames,
            self.runtime.steps,
            self.runtime.tick,
            elapsed,
            average_fps
        ));
        let reason = self.finish_reason.clone().unwrap_or_else(|| {
            if self.error.is_some() {
                "error".into()
            } else {
                "completed".into()
            }
        });
        PlayResult {
            reason,
            frames: self.frames,
            steps: self.runtime.steps,
            ticks: self.runtime.tick,
            elapsed,
            average_fps,
            script_name: self.runtime.vm.script_name.clone(),
            pc: Some(self.runtime.vm.pc),
            quit_requested: self.quit_requested,
            error: self
                .error
                .clone()
                .or_else(|| self.runtime.last_error.clone()),
        }
    }
}
