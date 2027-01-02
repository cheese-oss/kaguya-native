use super::*;

impl InteractiveApp {
    fn draw_generic_fallback_text(
        frame: &mut FrameBuffer,
        text: &str,
        rect: Rect,
        color: [u8; 4],
        renderer: &mut Option<TextRenderer>,
    ) {
        if text.trim().is_empty() || rect.width <= 0 || rect.height <= 0 {
            return;
        }
        if let Some(r) = renderer.as_mut() {
            let mut height = ((rect.height as f32 * 0.46).round() as i32).clamp(7, 28);
            loop {
                let (width, _) = r.measure_styled(text, height, 0, 0);
                if width <= (rect.width - 4).max(1) || height <= 7 {
                    break;
                }
                height -= 1;
            }
            let (width, line_height) = r.measure_styled(text, height, 0, 0);
            let x = rect.x + ((rect.width - width) / 2).max(0);
            let y = rect.y + ((rect.height - line_height) / 2).max(0);
            r.draw_styled_antialiased_outlined(frame, text, x, y, height, color, color, 0);
        } else {
            let char_w = 6 * 1;
            let mut scale = 1;
            if rect.height >= 24 && rect.width >= text.chars().count() as i32 * 6 * 2 {
                scale = 2;
            } else if rect.height >= 36
                && text.chars().count() as i32 * 6 * 3 <= rect.width
            {
                scale = 3;
            }
            let _ = char_w;
            let text_w = text.chars().count() as i32 * 6 * scale;
            let text_h = 7 * scale;
            let x = rect.x + ((rect.width - text_w) / 2).max(0);
            let y = rect.y + ((rect.height - text_h) / 2).max(0);
            draw_text(frame, text, x, y, color, scale, 0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_generic_confirm_overlay(
        &mut self,
        frame: &mut FrameBuffer,
        prompt_role: Option<&str>,
        layout: &GenericConfirmLayout,
        selected: usize,
        pressed: Option<usize>,
        options: &[String],
        fallback_prompt: &str,
    ) {
        self.ensure_confirm_overlay_assets();
        let overlay = self.ui_label_overlay.clone();
        let overlay_enabled = overlay.is_enabled();
        let mut renderer = self.text_renderer.take();
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 150]);
        // Small generic confirmation frame asset, otherwise readable fallback panel.
        let mut drew_frame = false;
        if let Some(asset) = self
            .overlay_state
            .confirm_overlay_assets
            .small_frame
            .clone()
        {
            match load_selection_asset_image(self.runtime.game(), &asset) {
                Ok(raw) => {
                    let draw_rect = if raw.positioned {
                        Rect::new(
                            raw.offset_x,
                            raw.offset_y,
                            raw.width as i32,
                            raw.height as i32,
                        )
                    } else {
                        layout.frame
                    };
                    let target = scaled_rect(draw_rect, frame.width, frame.height);
                    if target.width > 0 && target.height > 0 {
                        frame.draw_image_scaled(
                            &raw,
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                        );
                        drew_frame = true;
                    }
                }
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("app.confirm.small_frame_missing|{}", asset.cache_key()),
                        "app.confirm_overlay_fallback_label",
                        format!(
                            "confirm small frame art unavailable: {message}; drawing fallback frame"
                        ),
                    );
                }
            }
        }
        if !drew_frame {
            frame.fill_rect(
                layout.frame.x,
                layout.frame.y,
                layout.frame.width,
                layout.frame.height,
                [18, 22, 30, 238],
            );
            frame.draw_rect_outline(layout.frame, [220, 224, 232, 255], 1);
        }
        // Prompt strip asset (cleaned/labelled only when overlay enabled),
        // otherwise readable prompt text inside the same prompt geometry.
        let prompt_rect = layout.prompt.unwrap_or_else(|| {
            Rect::new(
                layout.frame.x + layout.frame.width / 10,
                layout.frame.y + layout.frame.height / 8,
                (layout.frame.width * 4 / 5).max(1),
                (layout.frame.height / 4).max(1),
            )
        });
        let mut drew_prompt = false;
        if let Some(role) = prompt_role {
            if self
                .overlay_state
                .confirm_overlay_assets
                .prompts
                .contains_key(role)
            {
                drew_prompt =
                    self.draw_confirm_prompt_asset(frame, role, &overlay, &mut renderer);
            }
            if !drew_prompt {
                if overlay_enabled {
                    if let Some(label) = overlay.confirm_label(role) {
                        let _ = draw_confirm_label_in_rect(
                            frame,
                            &overlay,
                            role,
                            "normal",
                            label,
                            prompt_rect,
                            None,
                            renderer.as_mut(),
                        );
                    } else {
                        Self::draw_generic_fallback_text(
                            frame,
                            fallback_prompt,
                            prompt_rect,
                            [255, 255, 255, 255],
                            &mut renderer,
                        );
                    }
                } else {
                    Self::draw_generic_fallback_text(
                        frame,
                        fallback_prompt,
                        prompt_rect,
                        [255, 255, 255, 255],
                        &mut renderer,
                    );
                }
            }
        } else if !fallback_prompt.is_empty() {
            Self::draw_generic_fallback_text(
                frame,
                fallback_prompt,
                prompt_rect,
                [255, 255, 255, 255],
                &mut renderer,
            );
        }
        // Yes / No buttons at the exact generic hit rectangles.
        for (offset, (role, rect, default_label)) in [
            ("yes", layout.yes, "Yes"),
            ("no", layout.no, "No"),
        ]
        .into_iter()
        .enumerate()
        {
            if offset == 1 && options.len() <= 1 {
                continue;
            }
            let state = if pressed == Some(offset) {
                "click"
            } else if selected == offset {
                "cursor"
            } else {
                "normal"
            };
            let mut drew_button = false;
            let has_button_asset = self
                .overlay_state
                .confirm_overlay_assets
                .yes
                .get(state)
                .or_else(|| self.overlay_state.confirm_overlay_assets.yes.get("normal"))
                .is_some()
                || self
                    .overlay_state
                    .confirm_overlay_assets
                    .no
                    .get(state)
                    .or_else(|| self.overlay_state.confirm_overlay_assets.no.get("normal"))
                    .is_some();
            if has_button_asset {
                drew_button =
                    self.draw_confirm_button_asset(frame, role, state, &overlay, &mut renderer);
            }
            if !drew_button {
                let is_selected = selected == offset;
                let (fill, border) = if role == "yes" {
                    if is_selected {
                        ([255, 126, 196, 255], [255, 255, 255, 255])
                    } else {
                        ([255, 126, 196, 235], [255, 255, 255, 255])
                    }
                } else if is_selected {
                    ([94, 163, 240, 255], [255, 255, 255, 255])
                } else {
                    ([94, 163, 240, 235], [255, 255, 255, 255])
                };
                frame.fill_rect(rect.x, rect.y, rect.width, rect.height, fill);
                frame.draw_rect_outline(rect, border, 1);
                let option_label = options
                    .get(offset)
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default_label);
                let overlay_label = if overlay_enabled {
                    overlay.confirm_label(role).map(str::to_string)
                } else {
                    None
                };
                if let Some(label) = overlay_label {
                    let _ = draw_confirm_label_in_rect(
                        frame,
                        &overlay,
                        role,
                        state,
                        &label,
                        rect,
                        None,
                        renderer.as_mut(),
                    );
                } else {
                    Self::draw_generic_fallback_text(
                        frame,
                        option_label,
                        rect,
                        [255, 255, 255, 255],
                        &mut renderer,
                    );
                }
            }
        }
        self.text_renderer = renderer;
    }

    fn draw_confirm_prompt_asset(
        &mut self,
        frame: &mut FrameBuffer,
        role: &str,
        overlay: &ResolvedUiLabelOverlay,
        renderer: &mut Option<TextRenderer>,
    ) -> bool {
        let Some(asset) = self
            .overlay_state
            .confirm_overlay_assets
            .prompts
            .get(role)
            .cloned()
        else {
            return false;
        };
        let raw = match load_selection_asset_image(self.runtime.game(), &asset) {
            Ok(raw) => raw,
            Err(message) => {
                self.note_overlay_diag_once(
                    format!("app.confirm.prompt_missing|{}|{role}", asset.cache_key()),
                    "app.confirm_overlay_fallback_label",
                    format!(
                        "confirm prompt art unavailable for role {role:?}: {message}; keeping fallback"
                    ),
                );
                return false;
            }
        };
        let draw_rect = if raw.positioned {
            Rect::new(
                raw.offset_x,
                raw.offset_y,
                raw.width as i32,
                raw.height as i32,
            )
        } else {
            confirm_prompt_safe_box(role, &overlay.boxes).unwrap_or(Rect::new(0, 0, 1, 1))
        };
        let target = scaled_rect(draw_rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return false;
        }
        if let Some(label) = overlay.confirm_label(role).map(str::to_string) {
            let key = asset.cache_key();
            match self
                .overlay_state
                .confirm_overlay_cache
                .clean_confirm_prompt(&key, &raw, role, &label, overlay, &overlay.boxes)
            {
                Ok(cleaned) => frame.draw_image_scaled(
                    &cleaned,
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                ),
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("app.confirm.prompt_clean|{key}|{role}"),
                        "app.confirm_overlay_clean_skipped",
                        format!(
                            "confirm prompt overlay cleaning skipped for {role:?}: {message}; drawing original art"
                        ),
                    );
                    frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
                }
            }
            let _ = draw_confirm_label(
                frame,
                overlay,
                role,
                "normal",
                &label,
                draw_rect.x,
                draw_rect.y,
                Some(&raw),
                renderer.as_mut(),
            );
        } else {
            frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
        }
        true
    }

    fn draw_confirm_button_asset(
        &mut self,
        frame: &mut FrameBuffer,
        role: &str,
        state: &str,
        overlay: &ResolvedUiLabelOverlay,
        renderer: &mut Option<TextRenderer>,
    ) -> bool {
        let state = crate::ui_labels::normalize_confirm_button_state(state);
        let states = if role == "yes" {
            &self.overlay_state.confirm_overlay_assets.yes
        } else if role == "no" {
            &self.overlay_state.confirm_overlay_assets.no
        } else {
            return false;
        };
        let Some(asset) = states.get(state).or_else(|| states.get("normal")).cloned() else {
            return false;
        };
        let raw = match load_selection_asset_image(self.runtime.game(), &asset) {
            Ok(raw) => raw,
            Err(message) => {
                self.note_overlay_diag_once(
                    format!("app.confirm.button_missing|{}|{role}|{state}", asset.cache_key()),
                    "app.confirm_overlay_fallback_label",
                    format!(
                        "confirm button art unavailable for {role}/{state}: {message}; keeping fallback"
                    ),
                );
                return false;
            }
        };
        let draw_rect = if raw.positioned {
            Rect::new(
                raw.offset_x,
                raw.offset_y,
                raw.width as i32,
                raw.height as i32,
            )
        } else {
            crate::ui_labels::confirm_button_expected_geometry(role, state)
                .map(|g| Rect::new(g.origin_x, g.origin_y, g.width, g.height))
                .unwrap_or(Rect::new(0, 0, 1, 1))
        };
        let target = scaled_rect(draw_rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return false;
        }
        if let Some(label) = overlay.confirm_label(role).map(str::to_string) {
            let key = asset.cache_key();
            match self
                .overlay_state
                .confirm_overlay_cache
                .clean_confirm_button(&key, &raw, role, state, &label, overlay, &overlay.boxes)
            {
                Ok(cleaned) => frame.draw_image_scaled(
                    &cleaned,
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                ),
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("app.confirm.button_clean|{key}|{role}|{state}"),
                        "app.confirm_overlay_clean_skipped",
                        format!(
                            "confirm button overlay cleaning skipped for {role}/{state}: {message}; drawing original art"
                        ),
                    );
                    frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
                }
            }
            let _ = draw_confirm_label(
                frame,
                overlay,
                role,
                state,
                &label,
                draw_rect.x,
                draw_rect.y,
                Some(&raw),
                renderer.as_mut(),
            );
        } else {
            frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
        }
        true
    }

    pub(super) fn draw_confirm_fallback_labels(
        &mut self,
        frame: &mut FrameBuffer,
        prompt_role: Option<&str>,
        hits: &[MenuHitRegion],
        selected: usize,
    ) {
        if !self.ui_label_overlay.is_enabled() {
            return;
        }
        let overlay = self.ui_label_overlay.clone();
        let mut renderer = self.text_renderer.take();
        if let Some(role) = prompt_role {
            if let Some(label) = overlay.confirm_label(role) {
                if let Some(g) = crate::ui_labels::confirm_prompt_expected_geometry(role) {
                    let _ = draw_confirm_label(
                        frame,
                        &overlay,
                        role,
                        "normal",
                        label,
                        g.origin_x,
                        g.origin_y,
                        None,
                        renderer.as_mut(),
                    );
                }
            }
        }
        for region in hits {
            let role = if region.index == 0 { "yes" } else { "no" };
            let state = if region.index as usize == selected {
                "cursor"
            } else {
                "normal"
            };
            if let Some(label) = overlay.confirm_label(role) {
                let _ = draw_confirm_label_in_rect(
                    frame,
                    &overlay,
                    role,
                    state,
                    label,
                    region.rect,
                    None,
                    renderer.as_mut(),
                );
            }
        }
        self.text_renderer = renderer;
    }

    pub(super) fn draw_title_return_confirm_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let options = vec!["Yes".to_string(), "Cancel".to_string()];
        let selected = self.title_return_confirm_selected.min(1);
        let (layout, hits) =
            generic_confirm_hits(frame.width, frame.height, Some("title"), &options, selected);
        self.draw_generic_confirm_overlay(
            frame,
            Some("title"),
            &layout,
            selected,
            None,
            &options,
            "Return to Title?",
        );
        hits
    }
}
