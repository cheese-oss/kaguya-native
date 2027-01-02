//! ANM command-list playback and the animations of the displayed layers.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::alp::{Animation, AnimationCommand};
use crate::binary::{Diagnostic, warn};
use crate::game::Game;
use crate::scr::LayerRecord;

/// Bound on the commands run in one update, so that a branch loop without a
/// wait cannot stall the program.
const MAX_COMMANDS_PER_UPDATE: usize = 65_536;

#[derive(Debug, Clone)]
pub struct Player {
    anim: Rc<Animation>,
    active: bool,
    paused: bool,
    wait: u32,
    position: usize,
    /// Frame index requested per slot; -1 means none.
    slots: Vec<i32>,
    /// Last frame shown per slot.
    shown: Vec<Option<usize>>,
    counters: Vec<i64>,
    current_value: u32,
}

impl Player {
    /// Load an animation. Unless paused, one update runs immediately.
    pub fn new(anim: Rc<Animation>, paused: bool, diagnostics: &mut Vec<Diagnostic>) -> Self {
        let slot_count = anim.slot_count;
        let branch_count = anim.branches.len();
        let mut player = Self {
            anim,
            active: true,
            paused,
            wait: 0,
            position: 0,
            slots: vec![-1; slot_count],
            shown: vec![None; slot_count],
            counters: vec![0; branch_count],
            current_value: 0,
        };
        if paused {
            let anim = Rc::clone(&player.anim);
            for command in &anim.commands {
                if let AnimationCommand::SetFrame { slot, frame } = *command {
                    player.set_slot(slot, frame);
                }
            }
        } else {
            player.update(diagnostics);
        }
        player
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Value stored by opcode 5.
    pub fn current_value(&self) -> u32 {
        self.current_value
    }

    /// Frame indices to draw, in ascending slot order.
    pub fn shown_frames(&self) -> impl Iterator<Item = usize> + '_ {
        self.shown.iter().filter_map(|frame| *frame)
    }

    fn set_slot(&mut self, slot: u32, frame: i32) {
        let slot = slot as usize;
        if slot >= self.slots.len() {
            return;
        }
        self.slots[slot] = frame;
        if frame == -1 {
            self.shown[slot] = None;
        } else if frame >= 0 && (frame as usize) < self.anim.frames.len() {
            self.shown[slot] = Some(frame as usize);
        }
        // Any other index keeps the previous frame.
    }

    /// One frame of playback.
    pub fn update(&mut self, diagnostics: &mut Vec<Diagnostic>) {
        if !self.active || self.paused {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let anim = Rc::clone(&self.anim);
        let mut wrapped = false;
        for _ in 0..MAX_COMMANDS_PER_UPDATE {
            if self.position >= anim.commands.len() {
                if !anim.loop_flag {
                    self.active = false;
                    return;
                }
                if wrapped {
                    diagnostics.push(warn(
                        "anim.loop_without_wait",
                        "looping animation ran a whole pass without a wait; update stopped",
                        None,
                    ));
                    self.position = 0;
                    return;
                }
                wrapped = true;
                self.position = 0;
            }
            let command = anim.commands[self.position];
            self.position += 1;
            match command {
                AnimationCommand::Nop => {}
                AnimationCommand::SetFrame { slot, frame } => self.set_slot(slot, frame),
                AnimationCommand::Wait(frames) => {
                    self.wait = frames;
                    return;
                }
                AnimationCommand::SetCounter(branch) | AnimationCommand::Branch(branch) => {
                    let index = branch as usize;
                    let Some(&(target, value)) = anim.branches.get(index) else {
                        diagnostics.push(warn(
                            "anim.missing_branch",
                            format!("animation uses missing branch {branch}; stopped"),
                            None,
                        ));
                        self.active = false;
                        return;
                    };
                    if matches!(command, AnimationCommand::SetCounter(_)) {
                        self.counters[index] = i64::from(value);
                    } else if value <= 0 {
                        self.position = target as usize;
                    } else if self.counters[index] != 0 {
                        self.counters[index] -= 1;
                        self.position = target as usize;
                    }
                }
                AnimationCommand::SetValue(value) => self.current_value = value,
            }
        }
        diagnostics.push(warn(
            "anim.command_budget",
            "animation ran too many commands without a wait; update stopped",
            None,
        ));
    }
}

#[derive(Debug, Clone)]
struct LayerAnimation {
    asset: String,
    anim: Rc<Animation>,
    player: Player,
}

/// Animations of the images currently listed by the scene layers, keyed by
/// layer slot and position in the layer's file list.
#[derive(Debug, Clone, Default)]
pub struct LayerAnimations {
    entries: BTreeMap<(i32, usize), LayerAnimation>,
    /// Assets already reported as unusable.
    failed: BTreeSet<String>,
    /// Resolved file list per layer slot at the last sync.
    slot_files: BTreeMap<i32, Vec<String>>,
}

fn resolved_file_fingerprint(resolved: &crate::game::ResolvedFile) -> String {
    format!(
        "{}|{}|{}|{}",
        resolved.kind,
        resolved.files_index,
        resolved.name,
        Game::image_cache_key(resolved)
    )
}

impl LayerAnimations {
    /// Load animations that newly appear in `layers` and drop the others. An
    /// animation that stays in the same layer slot with the same resolved file
    /// list keeps playing; clearing the slot or changing its resolved file list
    /// restarts the animation from its load-time state.
    pub fn sync(
        &mut self,
        game: &Game,
        layers: &BTreeMap<i32, LayerRecord>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let mut wanted = BTreeSet::new();
        let mut next_slot_files = BTreeMap::new();
        for (&slot, record) in layers {
            let files = game.resolve_layer_group(record.layer_group as i32, None);
            let fingerprint: Vec<String> = files
                .iter()
                .map(resolved_file_fingerprint)
                .collect();
            let files_changed = self.slot_files.get(&slot) != Some(&fingerprint);
            if files_changed {
                self.entries.retain(|(entry_slot, _), _| *entry_slot != slot);
            }
            next_slot_files.insert(slot, fingerprint);
            for (index, resolved) in files.iter().enumerate() {
                if resolved.kind != "archive" && resolved.kind != "loose" {
                    continue;
                }
                let asset = Game::image_cache_key(resolved);
                if self.failed.contains(&asset) {
                    continue;
                }
                let key = (slot, index);
                if !files_changed && self.entries.get(&key).is_some_and(|e| e.asset == asset) {
                    wanted.insert(key);
                    continue;
                }
                match game.get_animation(resolved, diagnostics) {
                    Ok(Some(anim)) => {
                        let player = Player::new(Rc::clone(&anim), false, diagnostics);
                        self.entries.insert(
                            key,
                            LayerAnimation {
                                asset,
                                anim,
                                player,
                            },
                        );
                        wanted.insert(key);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        diagnostics.push(warn(
                            "anim.load_failed",
                            format!("animation {:?} not usable: {error}", resolved.name),
                            None,
                        ));
                        self.failed.insert(asset);
                    }
                }
            }
        }
        self.entries.retain(|key, _| wanted.contains(key));
        self.slot_files = next_slot_files;
    }

    /// Advance every loaded animation by one frame.
    pub fn advance(&mut self, diagnostics: &mut Vec<Diagnostic>) {
        for entry in self.entries.values_mut() {
            entry.player.update(diagnostics);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.slot_files.clear();
    }

    pub fn get(&self, slot: i32, index: usize) -> Option<(&Animation, &Player)> {
        self.entries
            .get(&(slot, index))
            .map(|entry| (entry.anim.as_ref(), &entry.player))
    }
}
