use super::*;

impl InteractiveApp {
    fn ensure_command_strip_overlay_assets(&mut self) {
        if self.overlay_state.command_strip_overlay_assets_resolved {
            return;
        }
        let pack = self.selection_pack.as_deref().cloned().unwrap_or_default();
        let (mut assets, diagnostics) =
            resolve_command_strip_assets_for_game(self.runtime.game(), &pack);
        // Naming only Stop art (for replays) must leave the story's Title art.
        let explicit = &pack.assets.command_strip.buttons;
        if explicit.contains_key("stop") && !explicit.contains_key("title") {
            let mut unnamed = pack.clone();
            unnamed.assets.command_strip.buttons.remove("stop");
            let (mut discovered, _) =
                resolve_command_strip_assets_for_game(self.runtime.game(), &unnamed);
            if let Some(title) = discovered.buttons.remove("title") {
                assets.buttons.insert("title".into(), title);
            }
        }
        for diagnostic in diagnostics {
            self.runtime.vm.diagnostics.push(diagnostic);
        }
        self.overlay_state.command_strip_overlay_assets = Some(assets);
        self.overlay_state.command_strip_overlay_assets_resolved = true;
    }

    fn ensure_opacity_popup_overlay_assets(&mut self) {
        if self.overlay_state.opacity_popup_overlay_assets_resolved {
            return;
        }
        self.overlay_state.opacity_popup_overlay_assets =
            discover_opacity_popup_assets(self.runtime.game());
        self.overlay_state.opacity_popup_overlay_assets_resolved = true;
    }

    pub(super) fn ensure_confirm_overlay_assets(&mut self) {
        if self.overlay_state.confirm_overlay_assets_resolved {
            return;
        }
        let mut tokens = std::collections::BTreeMap::new();
        if let Some(ui) = self.ui_pack.as_ref() {
            for (key, token) in &ui.save_load.assets.state_tokens {
                tokens.insert(key.clone(), token.clone());
            }
        }
        if let Some(selection) = self.selection_pack.as_ref() {
            for (key, token) in &selection.assets.command_strip.state_tokens {
                tokens.entry(key.clone()).or_insert_with(|| token.clone());
            }
        }
        self.overlay_state.confirm_overlay_assets =
            discover_confirm_overlay_assets_with_tokens(self.runtime.game(), &tokens);
        self.overlay_state.confirm_overlay_assets_resolved = true;
    }

    fn command_strip_role_for_slot(slot: usize) -> &'static str {
        match slot {
            0 => "quick_load",
            1 => "quick_save",
            2 => "load",
            3 => "save",
            4 => "auto",
            5 => "skip",
            6 => "voice",
            7 => "opacity",
            8 => "likability",
            9 => "title",
            10 => "hide",
            _ => "quick_load",
        }
    }

    fn command_strip_state_for_slot(
        &self,
        slot: u8,
        is_hovered: bool,
        is_active: bool,
    ) -> &'static str {
        match slot {
            4 => {
                if is_hovered {
                    "target"
                } else if self.auto_mode {
                    "on2"
                } else {
                    "on"
                }
            }
            5 => {
                if is_hovered {
                    "target"
                } else if self.skip_mode {
                    "play"
                } else {
                    "off"
                }
            }
            6 | 7 => {
                if is_hovered {
                    "target"
                } else if is_active {
                    "click"
                } else {
                    "on"
                }
            }
            10 => {
                if is_hovered {
                    "target"
                } else {
                    "on"
                }
            }
            _ => {
                if is_hovered {
                    "target"
                } else if is_active {
                    "click"
                } else {
                    "on"
                }
            }
        }
    }

    fn command_slot_role_and_asset(
        &self,
        slot: usize,
        state: &str,
    ) -> (String, Option<SelectionAssetRef>) {
        let base_role = Self::command_strip_role_for_slot(slot);
        let Some(assets) = self.overlay_state.command_strip_overlay_assets.as_ref() else {
            return (base_role.to_string(), None);
        };
        if slot == 9 && self.scene_replay_running() {
            // Title art must not stand for Stop.
            let asset = assets
                .buttons
                .get("stop")
                .and_then(|button| command_strip_asset_for_state(button, state));
            return ("stop".to_string(), asset);
        }
        if slot == 9 {
            return title_stop_role_and_asset(&assets.buttons, state);
        }
        let asset = assets
            .buttons
            .get(base_role)
            .and_then(|button| command_strip_asset_for_state(button, state));
        (base_role.to_string(), asset)
    }

    fn overlay_hide_label(&self) -> Option<String> {
        let overlay = &self.ui_label_overlay;
        if !overlay.is_enabled() {
            return None;
        }
        if !overlay.boxes.command_strip_hide_label
            || !overlay.boxes.command_strip.contains_key("hide")
        {
            return None;
        }
        overlay.command_strip_label("hide").map(str::to_string)
    }

    fn draw_command_strip_placeholder_slot(
        &mut self,
        frame: &mut FrameBuffer,
        hit: &MenuHitRegion,
        slot: usize,
        role: &str,
        state: &str,
        overlay_label: Option<&str>,
        renderer: &mut Option<TextRenderer>,
    ) {
        let sy = frame.height.max(1) as f64 / 720.0;
        let sx = frame.width.max(1) as f64 / 1280.0;
        let font_height = ((11.0 * sy).round_ties_even() as i32).max(6).min(20);
        let render_scale = renderer
            .as_ref()
            .map(|r| font_height as f32 / r.pixel_size.max(1) as f32)
            .unwrap_or(0.0);
        let theme = self.runtime.ui_theme.clone();
        let hovered = self.command_strip.hovered_slot;
        let active_slot = self.command_strip.active_slot;
        let slot_u8 = slot as u8;
        let is_hovered = hovered == Some(slot_u8);
        let is_active = active_slot == Some(slot_u8)
            || (slot == 4 && self.auto_mode)
            || (slot == 5 && self.skip_mode);
        let fill = if is_hovered {
            theme.rgba(theme.selected_choice_color, Some(65))
        } else if is_active {
            [44, 64, 76, 225]
        } else {
            [16, 20, 28, 205]
        };
        frame.fill_rect(
            hit.rect.x,
            hit.rect.y,
            hit.rect.width,
            hit.rect.height,
            fill,
        );
        frame.draw_rect_outline(
            hit.rect,
            if is_hovered || is_active {
                [247, 101, 197, 255]
            } else {
                [150, 160, 176, 255]
            },
            1,
        );
        if let Some(label) = overlay_label {
            let role_rect = crate::ui::COMMAND_BUTTONS
                .get(slot)
                .map(|b| b.rect)
                .unwrap_or(Rect::new(0, 0, 1, 1));
            let _ = draw_command_strip_label(
                frame,
                &self.ui_label_overlay,
                role,
                state,
                label,
                role_rect.x,
                role_rect.y,
                None,
                renderer.as_mut(),
            );
            return;
        }
        let base_label = COMMAND_STRIP_LABELS
            .get(slot)
            .copied()
            .unwrap_or(if role.is_empty() { "Hide" } else { role });
        let label = if slot == 9 && self.scene_replay_running() {
            "Stop".to_string()
        } else if slot == 4 && self.auto_mode {
            "Auto ON".to_string()
        } else if slot == 5 && self.skip_mode {
            "Skip ON".to_string()
        } else {
            base_label.to_string()
        };
        let color = if self.command_slot_disabled(slot) {
            [110, 112, 120, 255]
        } else if is_hovered || is_active {
            [255, 255, 255, 255]
        } else {
            [220, 224, 232, 255]
        };
        let tx = hit.rect.x + (2.0 * sx).round().max(2.0) as i32;
        if let Some(renderer) = renderer.as_mut() {
            let metrics = renderer.metrics(render_scale);
            let ty = hit.rect.y + (hit.rect.height - metrics.line_height).max(0) / 2;
            renderer.draw(
                frame,
                &label,
                tx,
                ty,
                color,
                render_scale,
                Some((hit.rect.width - (tx - hit.rect.x) - 2).max(1)),
                "left",
                false,
            );
        } else {
            let available_w = (hit.rect.width - (tx - hit.rect.x) - 2).max(1);
            let fallback_scale =
                if frame.width >= 960 && label.chars().count() * 12 <= available_w as usize {
                    2
                } else {
                    1
                };
            let text_h = 7 * fallback_scale;
            let ty = hit.rect.y + (hit.rect.height - text_h).max(0) / 2;
            let max_chars = (available_w / (6 * fallback_scale).max(1)).max(1) as usize;
            let clipped: String = label.chars().take(max_chars).collect();
            draw_text(frame, &clipped, tx, ty, color, fallback_scale, 0);
        }
    }

    pub(super) fn draw_command_strip_overlay(&mut self, frame: &mut FrameBuffer, hits: &[MenuHitRegion]) {
        if !self.command_strip_visuals_noted {
            self.command_strip_visuals_noted = true;
            self.runtime.vm.add_diagnostic_simple(
                "app.command_strip_visuals",
                "command strip resolved at ui::COMMAND_BUTTONS geometry (y=690..719 design); the game's AP-2 art is used when discoverable, a plain fallback only when it is unavailable",
                "info",
            );
        }
        self.ensure_command_strip_overlay_assets();
        let mut renderer = self.text_renderer.take();
        let overlay = self.ui_label_overlay.clone();
        let overlay_enabled = overlay.is_enabled();
        let hovered = self.command_strip.hovered_slot;
        let active_slot = self.command_strip.active_slot;
        let hide_label = self.overlay_hide_label();
        for hit in hits {
            let slot = hit.index.max(0) as usize;
            if slot >= COMMAND_STRIP_LABELS.len() {
                continue;
            }
            let slot_u8 = slot as u8;
            let disabled = self.command_slot_disabled(slot);
            let is_hovered = !disabled && hovered == Some(slot_u8);
            let is_active = active_slot == Some(slot_u8)
                || (slot == 4 && self.auto_mode)
                || (slot == 5 && self.skip_mode);
            let state = if disabled {
                "off".to_string()
            } else {
                self.command_strip_state_for_slot(slot_u8, is_hovered, is_active)
                    .to_string()
            };
            let (role, asset) = self.command_slot_role_and_asset(slot, &state);
            let overlay_label = if slot == 10 {
                hide_label.clone()
            } else if overlay_enabled {
                overlay.command_strip_label(&role).map(str::to_string)
            } else {
                None
            };
            let mut drew_asset = false;
            if let Some(asset) = asset {
                match load_selection_asset_image(self.runtime.game(), &asset) {
                    Ok(raw) => {
                        let effective_state =
                            command_strip_effective_state_for_image(&role, &state, &raw);
                        let family = command_strip_state_family(&role, &effective_state);
                        let geometry_expected =
                            command_strip_expected_geometry(&role, &effective_state);
                        let has_override =
                            command_strip_box_override(&role, &effective_state, &overlay.boxes)
                                .is_some();
                        let geometry_ok = geometry_expected
                            .map(|g| {
                                raw.width as i32 == g.width
                                    && raw.height as i32 == g.height
                                    && (!raw.positioned
                                        || (raw.offset_x == g.origin_x
                                            && raw.offset_y == g.origin_y))
                            })
                            .unwrap_or(false);
                        if !geometry_ok && !has_override {
                            self.note_overlay_diag_once(
                                format!(
                                    "app.command_strip.corrupt|{}|{}|{}",
                                    asset.cache_key(),
                                    role,
                                    effective_state
                                ),
                                "app.command_strip_overlay_fallback_label",
                                format!(
                                    "in-game command-strip art for role {role:?} state {effective_state:?} has unexpected geometry; using fallback"
                                ),
                            );
                        } else {
                            let overlay_candidate = overlay_enabled
                                && overlay_label.is_some()
                                && !matches!(
                                    family,
                                    Some(CommandStripStateFamily::Range)
                                        | Some(CommandStripStateFamily::Hide)
                                )
                                && command_strip_default_text_box(&role, &effective_state)
                                    .is_some();
                            let draw_rect = if raw.positioned {
                                Rect::new(
                                    raw.offset_x,
                                    raw.offset_y,
                                    raw.width as i32,
                                    raw.height as i32,
                                )
                            } else {
                                crate::ui::COMMAND_BUTTONS[slot].rect
                            };
                            if overlay_candidate {
                                let label_text = overlay_label.as_deref().unwrap_or("");
                                let key = asset.cache_key();
                                let cleaned = self
                                    .overlay_state
                                    .command_strip_overlay_cache
                                    .borrow_mut()
                                    .clean_command_strip(
                                        &key,
                                        &raw,
                                        &role,
                                        &effective_state,
                                        label_text,
                                        &overlay,
                                        &overlay.boxes,
                                    );
                                match cleaned {
                                    Ok(cleaned) => {
                                        let target =
                                            scaled_rect(draw_rect, frame.width, frame.height);
                                        if target.width > 0 && target.height > 0 {
                                            frame.draw_image_scaled(
                                                &cleaned,
                                                target.x,
                                                target.y,
                                                target.width,
                                                target.height,
                                            );
                                            let _ = draw_command_strip_label(
                                                frame,
                                                &overlay,
                                                &role,
                                                &effective_state,
                                                label_text,
                                                draw_rect.x,
                                                draw_rect.y,
                                                Some(&raw),
                                                renderer.as_mut(),
                                            );
                                            drew_asset = true;
                                        }
                                    }
                                    Err(message) => {
                                        self.note_overlay_diag_once(
                                            format!(
                                                "app.command_strip.clean|{}|{}|{}",
                                                key, role, effective_state
                                            ),
                                            "app.command_strip_overlay_clean_skipped",
                                            format!(
                                                "in-game command-strip overlay cleaning skipped for {role:?}/{effective_state:?}: {message}; drawing original art"
                                            ),
                                        );
                                        let target =
                                            scaled_rect(draw_rect, frame.width, frame.height);
                                        frame.draw_image_scaled(
                                            &raw,
                                            target.x,
                                            target.y,
                                            target.width,
                                            target.height,
                                        );
                                        drew_asset = true;
                                    }
                                }
                            } else {
                                let target = scaled_rect(draw_rect, frame.width, frame.height);
                                frame.draw_image_scaled(
                                    &raw,
                                    target.x,
                                    target.y,
                                    target.width,
                                    target.height,
                                );
                                if let Some(label) = overlay_label.as_deref() {
                                    let _ = draw_command_strip_label(
                                        frame,
                                        &overlay,
                                        &role,
                                        &effective_state,
                                        label,
                                        draw_rect.x,
                                        draw_rect.y,
                                        Some(&raw),
                                        renderer.as_mut(),
                                    );
                                }
                                drew_asset = true;
                            }
                        }
                    }
                    Err(message) => {
                        self.note_overlay_diag_once(
                            format!(
                                "app.command_strip.missing|{}|{}",
                                asset.cache_key(),
                                role
                            ),
                            "app.command_strip_overlay_fallback_label",
                            format!(
                                "in-game command-strip art unavailable for role {role:?}: {message}; using fallback"
                            ),
                        );
                    }
                }
            } else {
                self.note_overlay_diag_once(
                    format!("app.command_strip.missing_asset|{slot}|{role}"),
                    "app.command_strip_overlay_fallback_label",
                    format!(
                        "in-game command-strip art missing for role {role:?}; keeping readable fallback control"
                    ),
                );
            }
            if !drew_asset {
                self.draw_command_strip_placeholder_slot(
                    frame,
                    hit,
                    slot,
                    &role,
                    &state,
                    overlay_label.as_deref(),
                    &mut renderer,
                );
            }
        }
        self.text_renderer = renderer;
    }

    fn draw_small_overlay_text(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        x: i32,
        y: i32,
        max_width: i32,
        font_height: i32,
        color: [u8; 4],
    ) {
        if let Some(renderer) = self.text_renderer.as_mut() {
            let scale = font_height as f32 / renderer.pixel_size.max(1) as f32;
            renderer.draw(
                frame,
                text,
                x,
                y,
                color,
                scale,
                Some(max_width.max(1)),
                "left",
                false,
            );
        } else {
            let fallback_scale = ((font_height + 3) / 7).max(1);
            let max_chars = (max_width.max(1) / (6 * fallback_scale)).max(1) as usize;
            let clipped: String = text.chars().take(max_chars).collect();
            draw_text(frame, &clipped, x, y, color, fallback_scale, 0);
        }
    }

    pub(super) fn draw_transparency_popup_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let rect = scaled_rect(TRANSPARENCY_POPUP, frame.width, frame.height);
        self.ensure_opacity_popup_overlay_assets();
        let overlay = self.ui_label_overlay.clone();
        let overlay_enabled = overlay.is_enabled();
        let mut renderer = self.text_renderer.take();
        let active_roles: Vec<&str> = if overlay_enabled {
            ["title", "min", "max"]
                .into_iter()
                .filter(|role| overlay.opacity_popup_label(role).is_some())
                .collect()
        } else {
            Vec::new()
        };
        let popup_asset = self
            .overlay_state
            .opacity_popup_overlay_assets
            .popup
            .clone();
        let cursor_asset = self
            .overlay_state
            .opacity_popup_overlay_assets
            .cursor_on
            .clone();
        let mut drew_asset = false;
        let mut popup_draw_rect = TRANSPARENCY_POPUP;
        if let Some(asset) = popup_asset {
            match load_selection_asset_image(self.runtime.game(), &asset) {
                Ok(raw) => {
                    popup_draw_rect = if raw.positioned {
                        Rect::new(
                            raw.offset_x,
                            raw.offset_y,
                            raw.width as i32,
                            raw.height as i32,
                        )
                    } else {
                        TRANSPARENCY_POPUP
                    };
                    let target = scaled_rect(popup_draw_rect, frame.width, frame.height);
                    if target.width > 0 && target.height > 0 {
                        if !active_roles.is_empty() {
                            let key = asset.cache_key();
                            match self
                                .overlay_state
                                .opacity_popup_overlay_cache
                                .clean_opacity_popup(
                                    &key,
                                    &raw,
                                    &active_roles,
                                    "title",
                                    &overlay,
                                    &overlay.boxes,
                                ) {
                                Ok(cleaned) => {
                                    frame.draw_image_scaled(
                                        &cleaned,
                                        target.x,
                                        target.y,
                                        target.width,
                                        target.height,
                                    );
                                }
                                Err(message) => {
                                    self.note_overlay_diag_once(
                                        format!("app.opacity_popup.clean|{key}"),
                                        "app.opacity_popup_overlay_clean_skipped",
                                        format!(
                                            "opacity popup overlay cleaning skipped: {message}; drawing original art"
                                        ),
                                    );
                                    frame.draw_image_scaled(
                                        &raw,
                                        target.x,
                                        target.y,
                                        target.width,
                                        target.height,
                                    );
                                }
                            }
                        } else {
                            frame.draw_image_scaled(
                                &raw,
                                target.x,
                                target.y,
                                target.width,
                                target.height,
                            );
                        }
                        for role in &active_roles {
                            if let Some(label) = overlay.opacity_popup_label(role) {
                                let _ = draw_opacity_popup_label(
                                    frame,
                                    &overlay,
                                    role,
                                    label,
                                    popup_draw_rect.x,
                                    popup_draw_rect.y,
                                    Some(&raw),
                                    renderer.as_mut(),
                                );
                            }
                        }
                        drew_asset = true;
                    }
                }
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("app.opacity_popup.missing|{}", asset.cache_key()),
                        "app.opacity_popup_overlay_fallback_label",
                        format!(
                            "opacity popup art unavailable: {message}; using fallback with readable labels and slider"
                        ),
                    );
                }
            }
        } else {
            self.note_overlay_diag_once(
                "app.opacity_popup.missing_asset".to_string(),
                "app.opacity_popup_overlay_fallback_label",
                "opacity popup art missing; using fallback with readable labels and slider"
                    .to_string(),
            );
        }
        if !drew_asset {
            frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [16, 20, 28, 238]);
            frame.draw_rect_outline(rect, [220, 224, 232, 255], 1);
            // Static track line.
            let track_design = Rect::new(
                TRANSPARENCY_POPUP.x + crate::ui::TRANSPARENCY_POPUP_SLIDER_LOCAL.x,
                TRANSPARENCY_POPUP.y + 15,
                163,
                8,
            );
            let track = scaled_rect(track_design, frame.width, frame.height);
            frame.fill_rect(track.x, track.y, track.width, track.height, [65, 150, 235, 255]);
            frame.draw_rect_outline(track, [157, 247, 255, 255], 1);
            let title_label = overlay
                .opacity_popup_label("title")
                .filter(|_| overlay_enabled);
            let min_label = overlay.opacity_popup_label("min").filter(|_| overlay_enabled);
            let max_label = overlay.opacity_popup_label("max").filter(|_| overlay_enabled);
            let small_font = ((11.0 * frame.height as f64 / 720.0).round_ties_even() as i32)
                .max(6)
                .min(20);
            if title_label.is_none() {
                let title_rect = scaled_rect(
                    Rect::new(TRANSPARENCY_POPUP.x + 104, TRANSPARENCY_POPUP.y + 37, 92, 22),
                    frame.width,
                    frame.height,
                );
                self.draw_small_overlay_text(
                    frame,
                    "Opacity",
                    title_rect.x,
                    title_rect.y,
                    title_rect.width.max(1),
                    small_font,
                    [255, 255, 255, 255],
                );
            }
            if min_label.is_none() {
                let min_rect = scaled_rect(
                    Rect::new(TRANSPARENCY_POPUP.x + 38, TRANSPARENCY_POPUP.y + 9, 27, 21),
                    frame.width,
                    frame.height,
                );
                self.draw_small_overlay_text(
                    frame,
                    "0%",
                    min_rect.x,
                    min_rect.y,
                    min_rect.width.max(1),
                    small_font,
                    [153, 172, 232, 255],
                );
            }
            if max_label.is_none() {
                let max_rect = scaled_rect(
                    Rect::new(TRANSPARENCY_POPUP.x + 232, TRANSPARENCY_POPUP.y + 9, 40, 21),
                    frame.width,
                    frame.height,
                );
                self.draw_small_overlay_text(
                    frame,
                    "100%",
                    max_rect.x,
                    max_rect.y,
                    max_rect.width.max(1),
                    small_font,
                    [184, 195, 224, 255],
                );
            }
            let hint_rect = scaled_rect(
                Rect::new(TRANSPARENCY_POPUP.x + 104, TRANSPARENCY_POPUP.y + 53, 170, 12),
                frame.width,
                frame.height,
            );
            self.draw_small_overlay_text(
                frame,
                "Drag slider; Esc closes",
                hint_rect.x,
                hint_rect.y,
                hint_rect.width.max(1),
                (small_font - 2).max(6),
                [210, 216, 228, 255],
            );
            for role in &active_roles {
                if let Some(label) = overlay.opacity_popup_label(role) {
                    let _ = draw_opacity_popup_label(
                        frame,
                        &overlay,
                        role,
                        label,
                        TRANSPARENCY_POPUP.x,
                        TRANSPARENCY_POPUP.y,
                        None,
                        renderer.as_mut(),
                    );
                }
            }
        }
        // Cursor is always drawn last, over the track/labels, at the raw value.
        let local_cursor = crate::ui::transparency_popup_cursor_local_rect(self.transparency_popup_value);
        let cursor_design = Rect::new(
            popup_draw_rect.x + local_cursor.x,
            popup_draw_rect.y + local_cursor.y,
            local_cursor.width,
            local_cursor.height,
        );
        let cursor_target = scaled_rect(cursor_design, frame.width, frame.height);
        let mut drew_cursor = false;
        if let Some(cursor) = cursor_asset.as_ref() {
            match load_selection_asset_image(self.runtime.game(), cursor) {
                Ok(cursor_img) => {
                    frame.draw_image_scaled(
                        &cursor_img,
                        cursor_target.x,
                        cursor_target.y,
                        cursor_target.width,
                        cursor_target.height,
                    );
                    drew_cursor = true;
                }
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("app.opacity_popup.cursor_missing|{}", cursor.cache_key()),
                        "app.opacity_popup_overlay_fallback_label",
                        format!(
                            "opacity popup cursor art unavailable: {message}; drawing fallback cursor"
                        ),
                    );
                }
            }
        }
        if !drew_cursor {
            let cw = cursor_target.width.max(1);
            let ch = cursor_target.height.max(1);
            frame.fill_rect(
                cursor_target.x,
                cursor_target.y,
                cw,
                ch,
                [82, 211, 136, 255],
            );
            frame.draw_rect_outline(
                cursor_target,
                [255, 255, 255, 255],
                1,
            );
        }
        self.text_renderer = renderer;
        vec![MenuHitRegion {
            index: 0,
            label: "Transparency".into(),
            rect,
        }]
    }

    pub(super) fn draw_likability_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        if self.likability_screen.is_none() {
            return Vec::new();
        }
        let names = self.likability_character_names();
        let mut renderer = self.text_renderer.take();
        let (hits, regions, diagnostics) = {
            let screen = self.likability_screen.as_mut().unwrap();
            let hits = screen.render(frame, renderer.as_mut(), &names);
            let regions = screen.text_regions.clone();
            let diagnostics = screen.drain_diagnostics();
            (hits, regions, diagnostics)
        };
        self.text_renderer = renderer;
        for diagnostic in &diagnostics {
            if diagnostic.level == "warning" {
                self.log(format!("warning: {}", diagnostic.message));
            }
        }
        self.runtime.vm.diagnostics.extend(diagnostics);
        self.last_likability_text_regions = regions
            .into_iter()
            .map(|region| LikabilityTextRegion {
                role: region.role,
                text: region.text,
                bounds: region.bounds,
                content: region.content,
            })
            .collect();
        self.sync_likability_fields();
        hits
    }
}
