use super::*;

/// Outline the fallback controller screen and make all of it "continue".
fn outline_continue_hit(frame: &mut FrameBuffer, options: &[String]) -> MenuHitRegion {
    let rect = scaled_rect(crate::ui::FULLSCREEN_BASE, frame.width, frame.height);
    frame.draw_rect_outline(rect, [80, 90, 110, 255], 1);
    MenuHitRegion {
        index: 0,
        label: options
            .first()
            .cloned()
            .unwrap_or_else(|| "Continue".into()),
        rect,
    }
}

impl InteractiveApp {
    /// Left-aligned text, in the bitmap font when no font is loaded.
    #[allow(clippy::too_many_arguments)]
    fn draw_ui_text(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        x: i32,
        y: i32,
        color: [u8; 4],
        scale: i32,
        max_width: i32,
        wrap: bool,
    ) {
        if let Some(renderer) = self.text_renderer.as_mut() {
            renderer.draw(
                frame,
                text,
                x,
                y,
                color,
                scale as f32,
                Some(max_width),
                "left",
                wrap,
            );
        } else {
            draw_text(frame, text, x, y, color, scale, 2);
        }
    }

    fn draw_menu_box(
        &mut self,
        frame: &mut FrameBuffer,
        title: &str,
        options: &[String],
        selected: usize,
        scroll: usize,
        footer: Option<&str>,
    ) -> (Vec<MenuHitRegion>, usize) {
        let (box_, regions, scale, start) =
            system_overlay_layout(frame.width, frame.height, options, selected, scroll);
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 150]);
        frame.fill_rect(box_.x, box_.y, box_.width, box_.height, [18, 22, 30, 238]);
        frame.draw_rect_outline(box_, [220, 224, 232, 255], scale.max(1));
        let theme = self.runtime.ui_theme.clone();
        let title_x = box_.x + (box_.width / 10).max(2);
        let title_y = box_.y + (2 * scale).max(1);
        if let Some(renderer) = self.text_renderer.as_mut() {
            renderer.draw(
                frame,
                title,
                title_x,
                title_y,
                [255, 255, 255, 255],
                scale as f32,
                None,
                "left",
                false,
            );
        } else {
            draw_text(
                frame,
                title,
                title_x,
                title_y,
                [255, 255, 255, 255],
                scale,
                2,
            );
        }
        for region in &regions {
            let is_selected = region.index as usize == selected;
            let prefix = if is_selected { "> " } else { "  " };
            let color = if is_selected {
                theme.rgba(theme.selected_choice_color, None)
            } else {
                theme.rgba(theme.text_color, None)
            };
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    &format!("{prefix}{}", region.label),
                    region.rect.x,
                    region.rect.y,
                    color,
                    scale as f32,
                    Some(region.rect.width),
                    "left",
                    false,
                );
            } else {
                let max_chars = (region.rect.width / (6 * scale).max(1)).max(1) as usize;
                let text = format!("{prefix}{}", region.label);
                let clipped: String = text.chars().take(max_chars).collect();
                draw_text(
                    frame,
                    &clipped,
                    region.rect.x,
                    region.rect.y,
                    color,
                    scale,
                    2,
                );
            }
        }
        if let Some(footer) = footer {
            let footer_y = (box_.bottom() - (14 * scale).max(12)).max(box_.y + 2);
            let footer_x = title_x;
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    footer,
                    footer_x,
                    footer_y,
                    [220, 224, 232, 255],
                    (scale.max(1) as f32) * 0.8,
                    Some((box_.width - (title_x - box_.x) * 2).max(1)),
                    "left",
                    true,
                );
            } else {
                draw_text(
                    frame,
                    footer,
                    footer_x,
                    footer_y,
                    [220, 224, 232, 255],
                    scale.max(1),
                    2,
                );
            }
        }
        (regions, start)
    }

    pub(super) fn draw_system_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        if self.system_page == SystemPage::Backlog {
            return self.draw_backlog_overlay(frame);
        }
        if self.save_load_v58_modal_active() {
            self.ensure_save_load_screen();
            self.ensure_pending_save_dialog_data(frame);
            let view = self.save_load_view();
            let (hits, diagnostics) = {
                let game = self.runtime.game();
                let screen = self
                    .save_load_screen
                    .as_mut()
                    .expect("save/load screen built");
                let hits = screen.render(game, frame, self.text_renderer.as_mut(), &view);
                let diagnostics = screen.drain_diagnostics();
                (hits, diagnostics)
            };
            if !diagnostics.is_empty() {
                for diagnostic in &diagnostics {
                    self.log(format!(
                        "save/load {}: {}",
                        diagnostic.level, diagnostic.message
                    ));
                }
                self.runtime.vm.diagnostics.extend(diagnostics);
            }
            self.last_save_load_hits = hits.clone();
            self.last_system_options = self.system_menu_options();
            return hits;
        }
        if self.system_page.is_confirm() {
            if self.message_covers_save_load_error() {
                return Vec::new();
            }
            return self.draw_confirm_overlay(frame);
        }
        let title = self.system_menu_title();
        let options = self.system_menu_options();
        let selected = if options.is_empty() {
            0
        } else {
            self.system_selected_index.min(options.len() - 1)
        };
        let footer_hint = self.system_menu_footer_hint();
        let footer = if let Some(message) = self.system_message.clone() {
            format!("{message}\n{footer_hint}")
        } else {
            footer_hint.into()
        };
        let scroll = self.system_scroll;
        let (hits, start) =
            self.draw_menu_box(frame, &title, &options, selected, scroll, Some(&footer));
        self.system_scroll = start;
        self.last_system_options = options;
        hits
    }

    pub(super) fn legacy_confirm_is_save_kind(&self) -> bool {
        matches!(
            self.system_page,
            SystemPage::ConfirmSave | SystemPage::ConfirmOverwrite | SystemPage::ConfirmLoad
        )
    }

    pub(super) fn legacy_confirm_prompt_role(&self) -> Option<&'static str> {
        match self.system_page {
            SystemPage::ConfirmQuickSave => Some("quick_save"),
            SystemPage::ConfirmQuickLoad => Some("quick_load"),
            SystemPage::ConfirmTitle => Some("title"),
            _ => None,
        }
    }

    fn draw_confirm_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        if self.system_page_is_save_dialog() {
            self.ensure_pending_save_dialog_data(frame);
        }
        let options = self.system_menu_options();
        let selected = if options.is_empty() {
            0
        } else {
            self.system_selected_index.min(options.len() - 1)
        };
        if !self.legacy_confirm_is_save_kind() {
            let prompt_role = self.legacy_confirm_prompt_role();
            let (layout, hits) = generic_confirm_hits(
                frame.width,
                frame.height,
                prompt_role,
                &options,
                selected,
            );
            let prompt_text = self.system_menu_title();
            self.draw_generic_confirm_overlay(
                frame,
                prompt_role,
                &layout,
                selected,
                None,
                &options,
                &prompt_text,
            );
            if matches!(self.quick_state.dialog, Some(QuickLoadDialogState::Error(_))) {
                let size = (layout.frame.height / 3).max(8);
                let ix = layout.frame.x + 12;
                let iy = layout.frame.y + (layout.frame.height - size) / 2;
                frame.fill_rect(ix, iy, size, size, [190, 40, 40, 255]);
                let bang = ((size as f32 / 8.0).round() as i32).max(1);
                draw_text(
                    frame,
                    "!",
                    ix + size / 3,
                    iy + size / 6,
                    [255, 255, 255, 255],
                    bang,
                    1,
                );
            }
            self.last_system_options = options;
            return hits;
        }
        let version = self.runtime.game().params.version;
        let (panel, hits, scale) =
            save_confirm_overlay_layout(frame.width, frame.height, version, &options, selected);
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 150]);
        frame.fill_rect(
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            [18, 22, 30, 238],
        );
        frame.draw_rect_outline(panel, [220, 224, 232, 255], scale.max(1));
        let theme = self.runtime.ui_theme.clone();
        let title = self.system_menu_title();
        let title_x = panel.x + (panel.width / 12).max(2);
        let title_y = panel.y + (6 * scale).max(2);
        self.draw_ui_text(
            frame,
            &title,
            title_x,
            title_y,
            [255, 255, 255, 255],
            scale,
            (panel.width - (title_x - panel.x) * 2).max(1),
            true,
        );
        for region in &hits {
            let is_selected = region.index as usize == selected;
            let fill = if is_selected {
                theme.rgba(theme.selected_choice_color, Some(60))
            } else {
                [32, 38, 48, 230]
            };
            frame.fill_rect(
                region.rect.x,
                region.rect.y,
                region.rect.width,
                region.rect.height,
                fill,
            );
            frame.draw_rect_outline(
                region.rect,
                if is_selected {
                    [247, 101, 197, 255]
                } else {
                    [180, 186, 198, 255]
                },
                1,
            );
            let color = if is_selected {
                theme.rgba(theme.selected_choice_color, None)
            } else {
                theme.rgba(theme.text_color, None)
            };
            let fx = region.rect.x + (region.rect.width / 10).max(2);
            let fy = region.rect.y + (region.rect.height / 3).max(1);
            self.draw_ui_text(
                frame,
                &region.label,
                fx,
                fy,
                color,
                scale,
                (region.rect.width - 4).max(1),
                true,
            );
        }
        if let Some(message) = self.system_message.clone() {
            let footer_y = (panel.bottom() - (10 * scale).max(8)).max(panel.y + 2);
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    &message,
                    title_x,
                    footer_y,
                    [220, 224, 232, 255],
                    (scale.max(1) as f32) * 0.8,
                    Some((panel.width - (title_x - panel.x) * 2).max(1)),
                    "left",
                    true,
                );
            } else {
                draw_text(
                    frame,
                    &message,
                    title_x,
                    footer_y,
                    [220, 224, 232, 255],
                    scale,
                    2,
                );
            }
        }
        self.draw_confirm_fallback_labels(frame, None, &hits, selected);
        self.last_system_options = options;
        hits
    }

    fn draw_backlog_visual_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let (width, height) = (frame.width, frame.height);
        let layout = self
            .ui_pack
            .as_ref()
            .and_then(|ui| ui.backlog.as_ref())
            .map(|pack| pack.layout.clone())
            .unwrap_or_default();
        let entries: Vec<BacklogRenderEntry> = self
            .backlog
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let has_voice = self
                    .backlog_voices
                    .get(index)
                    .map(|voices| !voices.is_empty())
                    .unwrap_or(false);
                BacklogRenderEntry::new(entry.speaker.clone(), entry.text.clone(), has_voice)
            })
            .collect();
        let max_scroll = backlog_max_scroll(entries.len());
        if self.system_scroll > max_scroll {
            self.system_scroll = max_scroll;
        }
        self.backlog_composition.scroll_offset = self.system_scroll;
        let controls = self.backlog_visual_controls();
        let shadow_enabled = self.runtime.ui_theme.text_shadow;
        let effect_mode = if self.runtime.ui_theme.text_anti_aliasing {
            2
        } else {
            1
        };
        let text_style = BacklogVisualTextStyle {
            shadow_enabled,
            effect_mode,
        };
        let visual = {
            let assets = self
                .backlog_visual_assets
                .as_ref()
                .expect("backlog visual assets resolved");
            render_backlog_visual(
                frame,
                assets,
                &layout,
                &entries,
                &controls,
                self.text_renderer.as_mut(),
                &text_style,
            )
        };
        self.system_scroll = visual.scroll;
        self.backlog_composition.scroll_offset = visual.scroll;
        if !entries.is_empty() {
            self.system_selected_index = visual.scroll.min(entries.len() - 1);
        }
        let hits = visual.hits.clone();
        self.last_backlog_visual = Some(visual);
        self.last_system_options = self.system_menu_options();
        let _ = (width, height);
        hits
    }

    fn draw_backlog_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        self.ensure_backlog_visual_resolution();
        self.draw_backlog_visual_overlay(frame)
    }

    pub(super) fn draw_music_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        if self.music_gallery_active {
            self.ensure_music_screen();
            let view = self.music_view.clone();
            let overlay = self.ui_label_overlay.clone();
            let (hits, diagnostics) = {
                let game = self.runtime.game();
                let renderer = self.text_renderer.as_mut();
                let Some(screen) = self.music_screen.as_mut() else {
                    return Vec::new();
                };
                let hits = screen.render(game, frame, renderer, &view, Some(&overlay));
                let diagnostics = screen.drain_diagnostics();
                (hits, diagnostics)
            };
            for diagnostic in diagnostics {
                if diagnostic.level == "warning" {
                    self.log(format!("warning: {}", diagnostic.message));
                }
                self.runtime.vm.diagnostics.push(diagnostic);
            }
            return hits;
        }
        let title = "Music".to_string();
        let options = self.music_menu_options();
        let selected = self
            .music_mode_selected
            .min(options.len().saturating_sub(1));
        let (panel, hits, toggle, scale) =
            music_overlay_layout(frame.width, frame.height, &options, selected);
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 170]);
        frame.fill_rect(
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            [18, 22, 30, 238],
        );
        frame.draw_rect_outline(panel, [220, 224, 232, 255], scale.max(1));
        frame.draw_rect_outline(toggle, [180, 186, 198, 255], 1);
        let theme = self.runtime.ui_theme.clone();
        let title_x = panel.x + (6 * scale).max(2);
        let title_y = panel.y + (6 * scale).max(2);
        self.draw_ui_text(
            frame,
            &title,
            title_x,
            title_y,
            [255, 255, 255, 255],
            scale,
            (panel.width - 8).max(1),
            false,
        );
        for region in &hits {
            let is_selected = region.index as usize == selected;
            let color = if is_selected {
                theme.rgba(theme.selected_choice_color, None)
            } else {
                theme.rgba(theme.text_color, None)
            };
            let prefix = if is_selected { "> " } else { "  " };
            let text = format!("{prefix}{}", region.label);
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    &text,
                    region.rect.x,
                    region.rect.y,
                    color,
                    scale as f32,
                    Some(region.rect.width),
                    "left",
                    true,
                );
            } else {
                let max_chars = (region.rect.width / (6 * scale).max(1)).max(1) as usize;
                let clipped: String = text.chars().take(max_chars).collect();
                draw_text(
                    frame,
                    &clipped,
                    region.rect.x,
                    region.rect.y,
                    color,
                    scale,
                    1,
                );
            }
        }
        let footer = "F1-F4: choose | Up/Down/Enter | Esc: back";
        let footer_y = (panel.bottom() - (9 * scale).max(8)).max(panel.y + 1);
        if let Some(renderer) = self.text_renderer.as_mut() {
            renderer.draw(
                frame,
                footer,
                panel.x + (4 * scale).max(2),
                footer_y,
                [220, 224, 232, 255],
                (scale.max(1) as f32) * 0.7,
                Some((panel.width - 8).max(1)),
                "left",
                true,
            );
        } else {
            draw_text(
                frame,
                footer,
                panel.x + 2,
                footer_y,
                [220, 224, 232, 255],
                scale.max(1),
                1,
            );
        }
        hits
    }

    pub(super) fn draw_controller_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let kind = self
            .controller_screen_kind
            .unwrap_or(ControllerScreenKind::DateChange);
        // The technical description is only for the screen opened by
        // --preview-controller-status.
        let (title, detail) = match self.controller_screen_info.as_ref() {
            Some(info) if self.controller_screen_debug => {
                let title = info
                    .screen_name
                    .clone()
                    .unwrap_or_else(|| format!("Controller Status {}", info.status));
                let mut detail = format!(
                    "status {} | action {} | state {} | kind {}",
                    info.status,
                    info.action,
                    info.state
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "-".into()),
                    kind.as_str()
                );
                if let Some(note) = &info.note {
                    detail.push_str(&format!("\n{note}"));
                }
                (title, detail)
            }
            _ => (MessageId::ScreenUnavailable.text().to_string(), String::new()),
        };
        let options = self.controller_screen_options.clone();
        let selected = self
            .controller_screen_selected
            .min(options.len().saturating_sub(1));
        if kind == ControllerScreenKind::TextScreen {
            frame.fill_rect(0, 0, frame.width, frame.height, [4, 6, 10, 255]);
            let selector = self.runtime.vm.variable(ScriptVariable::FreeTextSelector).unwrap_or(-1);
            let free_text_x = self.runtime.vm.variable(ScriptVariable::FreeTextX).unwrap_or(0);
            let free_text_y = self.runtime.vm.variable(ScriptVariable::FreeTextY).unwrap_or(0);
            let center = self.runtime.vm.variable(ScriptVariable::FreeTextCentered).unwrap_or(0) != 0;
            if selector >= 0 {
                if let Some(message) = self.runtime.vm.game.messages.messages.get(selector as usize) {
                    let display = self.runtime.vm.expand_raw_display_text(
                        &message.text_raw,
                        &message.text,
                    );
                    let items = crate::text::parse_display_string(&display);
                    let sy = frame.height as f64 / 720.0;
                    let sx = frame.width as f64 / 1280.0;
                    let height = ((26.0 * sy).round_ties_even() as i32).max(1);
                    let gap = ((18.0 * sy).round_ties_even() as i32).max(0);
                    let layout_style = crate::text::TextLayoutStyle::horizontal(height, 700, 0, gap);
                    let theme = self.runtime.ui_theme.clone();
                    let measured = if let Some(renderer) = self.text_renderer.as_mut() {
                        renderer.measure_display_items(&items, 0, 0, &layout_style)
                    } else {
                        let mut provider = crate::text::FallbackGlyphProvider::new();
                        crate::text::measure_display(&mut provider, &items, 0, 0, &layout_style)
                    };
                    let (width, height_rect) = measured
                        .map(|r| (r.width(), r.height()))
                        .unwrap_or((0, 0));
                    let mut x = free_text_x;
                    let mut y = free_text_y;
                    if center {
                        x -= width.div_euclid(2);
                        y -= height_rect.div_euclid(2);
                    }
                    let mode = if theme.text_anti_aliasing { 2 } else { 1 };
                    let mut effect = crate::text::EffectSpec::plain(theme.text_color).with_mode(mode);
                    if theme.text_shadow {
                        let dx = (((1.0 * sx).round_ties_even() as i32)).max(1);
                        let dy = (((2.0 * sy).round_ties_even() as i32)).max(1);
                        effect = effect.with_shadow([0, 0, 0], dx, dy);
                    }
                    if let Some(renderer) = self.text_renderer.as_mut() {
                        crate::text::draw_display_items(
                            renderer,
                            frame,
                            &items,
                            x,
                            y,
                            &layout_style,
                            &effect,
                        );
                    } else {
                        let mut provider = crate::text::FallbackGlyphProvider::new();
                        crate::text::draw_display_items(
                            &mut provider,
                            frame,
                            &items,
                            x,
                            y,
                            &layout_style,
                            &effect,
                        );
                    }
                }
            }
            return vec![outline_continue_hit(frame, &options)];
        }
        if kind.is_fullscreen() {
            frame.fill_rect(0, 0, frame.width, frame.height, [4, 6, 10, 255]);
            let theme = self.runtime.ui_theme.clone();
            let scale = if frame.width.min(frame.height) < 64 {
                1
            } else {
                (frame.width / 320).min(frame.height / 180).min(2).max(1)
            };
            let x = (frame.width / 10).max(4);
            let y = (frame.height / 8).max(4);
            let max_width = (frame.width - x * 2).max(1);
            let title_scale = if self.controller_screen_debug {
                scale + 1
            } else {
                scale
            };
            self.draw_ui_text(
                frame,
                &title,
                x,
                y,
                [255, 255, 255, 255],
                title_scale,
                max_width,
                true,
            );
            let note = if detail.is_empty() {
                detail
            } else {
                format!("{detail}\n\nEnter/Space/Esc/click: continue")
            };
            self.draw_ui_text(
                frame,
                &note,
                x,
                y + (20 * scale).max(14),
                theme.rgba(theme.text_color, None),
                scale,
                max_width,
                true,
            );
            return vec![outline_continue_hit(frame, &options)];
        }
        let footer = if detail.is_empty() {
            "Enter/Space/Esc/click: continue".to_string()
        } else {
            format!("{detail}\nEnter/Space/Esc/click: continue")
        };
        let (hits, _) = self.draw_menu_box(frame, &title, &options, selected, 0, Some(&footer));
        hits
    }

    pub(super) fn draw_name_dialog_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let (hits, diagnostics) = {
            let Some(dialog) = self.name_dialog.as_mut() else {
                return Vec::new();
            };
            let game = &self.runtime.vm.game;
            let hits = dialog.render_with_renderer(game, frame, self.text_renderer.as_mut());
            let diagnostics = std::mem::take(&mut dialog.diagnostics);
            (hits, diagnostics)
        };
        self.runtime.vm.diagnostics.extend(diagnostics);
        hits
    }

    pub(super) fn draw_title_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        if self.stylized_title_screen() {
            let (hits, diagnostics) = {
                let Some(screen) = self.title_screen.as_mut() else {
                    return Vec::new();
                };
                let game = &self.runtime.vm.game;
                let hits = screen.render_with_renderer(game, frame, self.text_renderer.as_mut());
                let diagnostics = std::mem::take(&mut screen.diagnostics);
                (hits, diagnostics)
            };
            self.runtime.vm.diagnostics.extend(diagnostics);
            return hits;
        }
        let options = if self.title_menu_options.is_empty() {
            TITLE_MENU_LABELS
                .iter()
                .map(|s| (*s).to_string())
                .collect::<Vec<_>>()
        } else {
            self.title_menu_options.clone()
        };
        let selected = if options.is_empty() {
            0
        } else {
            self.title_menu_selected.min(options.len() - 1)
        };
        let (panel, hits, scale) =
            title_overlay_layout(frame.width, frame.height, &options, selected);
        frame.fill_rect(0, 0, frame.width, frame.height, [8, 10, 16, 255]);
        frame.fill_rect(
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            [18, 22, 30, 235],
        );
        frame.draw_rect_outline(panel, [220, 224, 232, 255], scale.max(1));
        let theme = self.runtime.ui_theme.clone();
        let (title, subtitle, company) = {
            let params = &self.runtime.game().params;
            (
                Some(params.title.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.options.title.clone()),
                params.subtitle.clone(),
                params.maker_name.clone(),
            )
        };
        let title_x = panel.x + (8 * scale).max(2);
        let title_y = panel.y + (8 * scale).max(2);
        let max_width = (panel.width - 16 * scale).max(1);
        self.draw_ui_text(
            frame,
            &title,
            title_x,
            title_y,
            [255, 255, 255, 255],
            scale + 1,
            max_width,
            true,
        );
        let mut info_y = title_y + (20 * scale).max(14);
        for line in [subtitle, company] {
            if line.is_empty() {
                continue;
            }
            self.draw_ui_text(
                frame,
                &line,
                title_x,
                info_y,
                [210, 216, 228, 255],
                scale,
                max_width,
                true,
            );
            info_y += (12 * scale).max(9);
        }
        for region in &hits {
            let is_selected = region.index as usize == selected;
            let fill = if is_selected {
                theme.rgba(theme.selected_choice_color, Some(70))
            } else {
                [28, 34, 46, 230]
            };
            frame.fill_rect(
                region.rect.x,
                region.rect.y,
                region.rect.width,
                region.rect.height,
                fill,
            );
            frame.draw_rect_outline(
                region.rect,
                if is_selected {
                    [247, 101, 197, 255]
                } else {
                    [150, 158, 174, 255]
                },
                scale.max(1),
            );
            let color = if is_selected {
                theme.rgba(theme.selected_choice_color, None)
            } else {
                theme.rgba(theme.text_color, None)
            };
            let text = format!("{} {}", if is_selected { ">" } else { " " }, region.label);
            let tx = region.rect.x + (4 * scale).max(2);
            let ty = region.rect.y + (region.rect.height / 3).max(1);
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    &text,
                    tx,
                    ty,
                    color,
                    scale as f32,
                    Some((region.rect.width - 6).max(1)),
                    "left",
                    false,
                );
            } else {
                draw_text(frame, &text, tx, ty, color, scale, 1);
            }
        }
        let hint = "Up/Down: select  Enter: confirm  Esc/Tab/right-click: system menu";
        let footer = match &self.title_menu_message {
            Some(message) => format!("{message}\n{hint}"),
            None => hint.to_string(),
        };
        let footer_y = (panel.bottom() - (13 * scale).max(10)).max(panel.y + 2);
        if let Some(renderer) = self.text_renderer.as_mut() {
            renderer.draw(
                frame,
                &footer,
                title_x,
                footer_y,
                [210, 216, 228, 255],
                (scale.max(1) as f32) * 0.8,
                Some(max_width),
                "left",
                true,
            );
        } else {
            draw_text(
                frame,
                &footer,
                title_x,
                footer_y,
                [210, 216, 228, 255],
                scale.max(1),
                2,
            );
        }
        hits
    }

    pub(super) fn draw_pause_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let (box_, regions, scale) =
            pause_overlay_layout(frame.width, frame.height, &self.pause_options);
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 140]);
        frame.fill_rect(box_.x, box_.y, box_.width, box_.height, [18, 22, 30, 235]);
        frame.draw_rect_outline(box_, [220, 224, 232, 255], scale.max(1));
        let theme = self.runtime.ui_theme.clone();
        let title_y = box_.y + (box_.height / 8).max(2);
        let title_x = box_.x + (box_.width / 8).max(2);
        if let Some(renderer) = self.text_renderer.as_mut() {
            renderer.draw(
                frame,
                "PAUSED",
                title_x,
                title_y,
                [255, 255, 255, 255],
                scale as f32,
                None,
                "left",
                false,
            );
        } else {
            draw_text(
                frame,
                "PAUSED",
                title_x,
                title_y,
                [255, 255, 255, 255],
                scale,
                2,
            );
        }
        for region in &regions {
            let selected = region.index as usize == self.pause_selected_index;
            let prefix = if selected { "> " } else { "  " };
            let color = if selected {
                theme.rgba(theme.selected_choice_color, None)
            } else {
                theme.rgba(theme.text_color, None)
            };
            if let Some(renderer) = self.text_renderer.as_mut() {
                renderer.draw(
                    frame,
                    &format!("{prefix}{}", region.label),
                    region.rect.x,
                    region.rect.y,
                    color,
                    scale as f32,
                    None,
                    "left",
                    false,
                );
            } else {
                draw_text(
                    frame,
                    &format!("{prefix}{}", region.label),
                    region.rect.x,
                    region.rect.y,
                    color,
                    scale,
                    2,
                );
            }
        }
        regions
    }
}
