#![recursion_limit = "512"]
//! A player for games of the Kaguya engine.
//!
//! The format layer has binary readers, LINK archives, BMR compression,
//! image/animation/PNG codecs, message.dat, params.dat, SCR scripts and the
//! manifest-driven [`game`] loader; the script VM and the screens build on it.

mod legacy_keys;
pub mod alp;
pub mod anim;
pub mod app;
pub mod audio;
pub mod backlog;
pub mod binary;
pub mod cache;
pub mod cli;
pub mod compression;
pub mod controller;
pub mod effects;
pub mod fonts;
pub mod gallery;
pub mod game;
pub mod input;
pub mod likability;
pub mod map_screen;
mod likability_overlay;
pub mod link6;
pub mod message;
pub mod music;
pub mod original_save;
pub mod page_screen;
pub mod params;
pub mod persistence;
pub mod picture_choice;
pub mod player_messages;
pub mod png;
pub mod quick_save;
pub mod render;
pub mod runtime;
pub mod save_load;
pub mod scr;
mod screen_assets;
mod screen_util;
pub mod sdl3;
pub mod selection;
mod selection_buttons;
pub mod system;
pub mod text;
pub mod title;
pub mod ui;
pub mod ui_labels;
pub mod pack_file;
pub mod ui_pack;
pub mod unread;
pub mod variables;
pub mod vm;

pub use cli::cli_main;
