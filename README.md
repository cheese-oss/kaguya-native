# Kaguya Native

Clean-room Linux-native implementation of the Atelier Kaguya "Kaguya ADV" engine formats and runtime.

The Rust implementation in `native/` builds the `kaguya-native` binary.

Game assets are not included. Original game data must be supplied locally for inspection, headless execution, and interactive play.

## License

AGPL-3.0-only. See [LICENSE](LICENSE).

## Requirements

- Rust toolchain with edition 2024 support.
- Linux with an SDL3 shared library (`libSDL3.so.0` or `libSDL3.so`) for interactive `play`. SDL3 is loaded dynamically; `--sdl-library PATH` or `KAGUYA_SDL3_LIBRARY` selects another path. Headless `run` and inspection commands do not need SDL3, and `play --backend synthetic` supports display-less smoke tests.
- Optional TrueType/OpenType/TTC font for rendered text. Fonts are discovered from `--font PATH`, `KAGUYA_FONT`, game-directory files, fontconfig, or common system font paths; without one, the built-in 5x7 bitmap fallback is used.
- Audio playback in `play` uses SDL3 streams for Ogg Vorbis/WAV when available and falls back to silent playback.

## Build and test

From the repository root:

```sh
cd native && cargo test
cd native && cargo build --release
```

The release binary is `native/target/release/kaguya-native`. Copy or install that binary into a directory on `PATH` for the examples below, or invoke it by path.

## Command overview

Run `kaguya-native --help` for the command list and `kaguya-native <command> --help` for full options.

| Command | Description |
| --- | --- |
| `archive` | Inspect or extract LINK archives (`.arc`); supports `--params`/`--key-hex` keys and combined encryption policies. |
| `image` | Decode `AP*`/`BMP` images and optionally write PNG. |
| `anim` | Inspect `AN*`/`PL` containers; decode `AN*` frames to PNG. |
| `message` | Inspect `message.dat`, including encoding options, placeholders, and SJIS extension tables. |
| `params` | Inspect `params.dat`. |
| `script` | Inspect or disassemble `.scr` scripts. |
| `save` | Inspect original build-D save files (`save inspect FILE`) or enumerate a save directory (`save dir DIR`). |
| `run` | Run a game directory headlessly with deterministic 60 Hz time. |
| `play` | Play a game directory in an interactive SDL3 window. |

## Usage examples

### Inspect format files

```sh
kaguya-native archive ARCHIVE --json
kaguya-native archive ARCHIVE --params GAME/params.dat --extract OUTDIR
kaguya-native image IMAGE -o out.png
kaguya-native anim ANIM.ANM --json
kaguya-native anim ANIM.ANM --frame 0 --out frame0.png
kaguya-native message GAME/message.dat --encoding cp932 --encoding-errors replace
kaguya-native params GAME/params.dat --json
kaguya-native script SCRIPT.scr --disasm
kaguya-native save dir GAME/Save --json
```

### Headless run

```sh
kaguya-native run GAMEDIR --steps 5000 --json
kaguya-native run GAMEDIR --script 0 --choices 0,1 --frame-out frame.png --save-state state.json
```

`run` executes scripts without a window; `--time-limit SECONDS`, `--startup new|load`, `--replay INDEX:POSITION`, `--build-profile A|B|C|D`, `--encoding NAME`, and `--load-state PATH` are also available. See `kaguya-native run --help`.

### Interactive play

```sh
kaguya-native play GAMEDIR
kaguya-native play GAMEDIR --sdl-library /path/to/libSDL3.so.0 --font /path/to/font.ttf
kaguya-native play GAMEDIR --save-dir SAVES --verbose --json
kaguya-native play GAMEDIR \
  --title-pack title.json \
  --selection-pack selection.json \
  --ui-pack ui.json \
  --ui-label-overlay overrides --ui-labels labels.json
```

Common `play` options:

- `--sdl-library PATH`: load SDL3 from an explicit path (also `KAGUYA_SDL3_LIBRARY`).
- `--font PATH`: select the text font; `--font-size PX` sets its size, and `--no-font` keeps the bitmap fallback.
- `--save-dir PATH`: override the save directory (default `GAMEDIR/Save`; also `KAGUYA_SAVE_DIR`). Runtime config defaults to `native_config.json` in the save directory; use `--config PATH` or `--no-config` to change or disable it.
- `--title-pack PATH`: optional clean-room JSON pack for title/menu and character-name screen selectors, roles, and layout.
- `--selection-pack PATH`: optional clean-room JSON pack for the build C/D status-13 selection screen.
- `--ui-pack PATH`: optional schema_version 1 JSON UI pack for save/load and config screens, including layout, asset selectors, and labels, and for title data such as the [gauge popup](#gauge-popup). A pack supplies art and positions for the save/load screen of the game's engine generation; it never chooses which screen is shown.
- `--mouse-click ACTION:BUTTON`: assign a mouse button to an action in the story; repeatable. `ACTION` is `window-erase`, `save`, `load`, `skip` or `auto`; `BUTTON` is `right`, `left`, `middle` or `none`. Without the option, the right button does what the game's `env.ini` sets, or erases the window.
- `--ui-label-overlay off|overrides|on|auto`: enable the engine-side translated UI label overlay (`off` leaves baked art untouched).
- `--ui-labels PATH`: optional JSON label overrides for title, name-dialog, and save/load roles.
- `--verbose`: emit runtime logs to stderr.
- `--json`: print machine-readable run result, state, diagnostics, events, and save-slot data.

One pack file for a game, as the pack generator writes it, can be given as `--ui-pack` alone: the player then uses its title and name-dialog data and, when it has a `selection`, `assets` or `five_card` section, its selection data too. A `--title-pack` or `--selection-pack` given as well replaces that data as a whole. The same file may also be given in several of the three roles. Only a top-level key that no reader knows is reported.

The title, selection, UI, and label JSON files are optional user-supplied overrides; none are bundled with this repository. Missing or empty pack selectors fall back to deterministic asset discovery and clean-room fallback screens where assets are unavailable. Game assets, saves, and external pack/label files remain local to the user.

### Route selection screen

The screen is used with the pointer. Esc, Tab and F10 open the system menu over it, with **Save**, **Load**, **Config**, **Return to title**, **Resume** and **Quit** (in a scene replay: **Config**, **Stop scene replay**, **Resume**). Closing the menu, also with Esc or right-click, returns to the waiting screen; auto and skip mode stay as they were. On a branch page Esc and right-click close the page, and Tab and F10 do nothing.

On the main view F5, F6, F7, F8 and F9 do what the Save, Load, Quick save, Quick load and Likability strip buttons do (F9 only when the title has a likability screen). Each acts once per press, and none acts with Ctrl held, on a branch page, during a scene replay or while another screen or box is on top.

A script's selection is never passed over. A five-card screen without a `cards` list in its title data shows five plain choices and **Pass**, with nothing locked, and says so in the log file. When neither the title data nor the pictures show which screen it is, the player can load a save or return to the title.

### Save and load screens

The engine generation of the game decides the screen:

| | v5.7 (older) | v5.8 and later |
|---|---|---|
| Cards per page | 6 (3x2) | 8 (4x2) |
| Pages | tabs; 1 to 1000, listed when they hold a save or were added | 50 fixed |
| Quick and auto saves | 6 each | 8 each |

Both ask before saving, overwriting, loading and deleting. Arrows move between cards, Enter or Space chooses, Delete removes the selected save, PgUp and PgDn change the page, Tab changes the category on the Load screen, and Esc or right-click goes back.

The page display on the Save screen and on Load's Normal category opens a list of pages down the right side. A row shows its page, the up and down buttons and the wheel scroll one row, the slider can be dragged, and Esc or right-click closes the list; nothing under it reacts. Up and Down move between the rows and Enter chooses.

- v5.7 lists the existing pages, ten at a time. Buttons, rows and keys act when pressed and repeat when held; PgUp, PgDn and a click beside the slider's thumb move ten rows.
- v5.8 lists all 50 pages, eleven at a time, marks pages that hold saves and the page of the newest one. Buttons and rows act on release; a click on the slider's track moves the thumb there. Only the newest save of a category wears the NEW badge, and Save and Load each reopen on the page they last showed until the player is closed.

On the v5.7 screen:

- Click a page tab to show it, or the X on a tab to delete its six saves. The arrows beside the tabs select the previous or next listed page and stop at the first and last.
- **Add page** adds the page one above the highest listed number; after page 1000 it takes the lowest number not listed, and with all 1000 listed it says that no more pages can be added. The page list is kept in your settings, so an added page with no saves is still there the next time.
- Load has Normal, Quick and Auto categories; Quick and Auto each have a delete-all button.
- A click acts when the button is released over the control it was pressed on.
- Cards show the date and time; the caption is in the confirmation.
- Saves made with earlier versions of this player keep their places: slots 1 to 6 are page 1, slots 7 to 12 page 2, and so on. Quick and auto saves numbered above 6 are not shown, and their files are left as they are.

In a UI pack, a v5.7 layout is marked `"version": "v5.7"`. A layout made for the other generation is ignored, with its assets, and reported. A bad field or a picture of the wrong size is reported and replaced by its default. Whatever the pack does not supply is drawn as a plain panel in the same place; unlike the v5.8 screen, the v5.7 screen does not search the game's archives for art without a pack.

### Gauge popup

Some newer titles raise character gauges with a short popup between two lines (script program 23). It needs the `page_screen` section of the `--ui-pack` file, which the pack generator writes; it names the gauge variables, the pictures and the sound. The popup is drawn over the scene, counts up and closes by itself, and then the new values are stored. A left click or Enter jumps to the final values, and a second one closes it. Ctrl or skip mode closes it at once. No other input does anything.

Without a usable section there is no popup, no variable changes and the story goes on; the log says `page_screen.data_missing` or `page_screen.data_invalid`. A headless `run` takes no UI pack, so it always does this.

### Messages and the log

Messages shown to the player say what happened and what can be done; all of them are listed in `native/src/player_messages.rs`. A script error in a story or a replay opens a box, and the title screen follows after OK (Enter, Esc, Space or a click on OK). A replay that cannot start returns to the Scene gallery, and failed saves, loads and deletions leave you on the screen you were on. Missing or damaged voices, sounds, pictures and movies show nothing.

The technical detail (script, position, instruction, paths, library errors) goes to `kaguya-native.log` in the save directory, and to the diagnostics and logs of `--json` and `--verbose`. A missing or damaged file is logged once per session. The log is rotated at 1 MB. If `native_config.json` or `env.ini` cannot be read, defaults are used and the old file is kept (an unreadable `native_config.json` is copied to `*.unreadable`).

Screens opened with `--preview-controller-status` keep their technical text. Headless `run` output and exit codes are unchanged.

### Text, auto mode and skip mode

The settings screen has **Text Speed** (0 shows a line at once, 1 is the fastest timed reveal, 4 the slowest; default 2) and **Auto Wait** (0 to 4; default 1). Each is read from `native_config.json`, else from the title's `env.ini`, else the default. The first advance input completes a line that is still appearing. Auto mode waits `max(30, glyphs) * wait` updates after the line is complete; skip mode and Ctrl pass one line per update. Auto and skip are off at every start unless `--auto` or `--skip` is given; the config does not store them.

For testing, `--auto-delay FRAMES` replaces the auto delay and `--skip-delay FRAMES` holds each skipped line longer. An `auto_delay_frames` entry in an older config is ignored.

### History log and read state

Backspace opens the log: four entries at a time, newest at the bottom. Up/Down and the wheel move one entry, PgUp/PgDn four. Right-click, Backspace or Esc closes it, and the line underneath continues where it was. A title without log artwork gets the same screen with plain panels.

A line counts as read from the moment it is shown; it keeps its unread colour until you leave it. Read lines and choices are kept in `native_config.json` and in `unread.ini` in the save directory, which the original program also uses. `unread.ini` is updated on every save and on exit: flags set there are kept, and a damaged file or one that does not fit the title is first copied to `unread.ini.bak` (`.bak1`, ...). Turning off original-format export (`--no-original-save-export`, or **Original Export** in the settings; on by default) also stops writing `unread.ini`. Loading a save never turns a read line unread.

### Scene replay

A replay chosen in the Scene gallery ends at the scene's register instruction (0x16): the picture fades to black while the sounds go on, then the gallery returns on the same tab. **Stop** (the ninth command-strip button) or **Stop scene replay** in the system menu (Tab/F10) does the same without asking. Save, load, quick save, quick load and the likability screen are unavailable meanwhile. Afterwards all script variables are 0 and auto and skip are off. Ctrl completes the fades. A headless `run` of a replay ends at 0x16 with the reason `scene_replay_end`.

Optional entries describe the title's own data:

```json
{
  "schema_version": 1,
  "gallery": { "config": { "bgm_ref": "example_gallery_theme" } },
  "selection": {
    "assets": {
      "command_strip": {
        "buttons": {
          "stop": {
            "on": "example_stop_on",
            "target": "example_stop_hover",
            "click": "example_stop_down"
          }
        }
      }
    }
  }
}
```

- `gallery.config.bgm_ref` (in the `--ui-pack` file): the music of the Scene and picture galleries.
- `title.bgm_ref` (in the `--title-pack` file, for example `{ "title": { "bgm_ref": "example_title_theme" } }`): the music of the title screen.
- `selection.bgm_ref` (in the `--ui-pack` file), or top-level `bgm_ref` in a `--selection-pack` file: the music of the route selection screen. One name serves every time of day, for example `{ "selection": { "bgm_ref": "example_map_theme" } }`; a list gives one per time of day (variable 45 = 0, 1, 2; other values use the first), for example `{ "bgm_ref": ["example_noon", "example_evening", "example_night"] }`. With a `--selection-pack`, only that file's entry counts.
- `command_strip.buttons.stop` (under `selection` in the `--ui-pack` file, or at `assets.command_strip` in a `--selection-pack` file): art for the Stop button. It must be positioned AP-2 art of the engine's sizes: `on`/`off` 45x19 at (1146,695), `target` 81x24 at (1128,693), `click` 87x30 at (1125,690). Without usable art a plain button labelled "Stop" is drawn.

### Screen music

Each `bgm_ref` is a sound name in the game's archives or a loose file. The tracks loop, follow the music volume and mute settings, and change at once when the new screen appears. Between the title screen and the galleries the old screen first wipes closed, with its music still playing, and the new one wipes open; no input is taken meanwhile, and Ctrl completes the wipes. A track that is already playing is not restarted. The title screen, the Scene gallery and the selection screen also stop voice and effects. The selection screen's track goes on after it closes, until the script's next music instruction; without an entry it leaves the music as it is. A track named while music is muted starts when music is unmuted, at the latest when the settings screen closes. The music gallery starts silent. Without an entry, entering that screen leaves the music as it is, except that music left by a story or a replayed scene stops. Galleries opened during a story leave its music alone.

Run `kaguya-native play --help` for the complete option and control reference (keyboard, mouse, controller preview, replay, state save/load, audio, window sizing, and auto/skip settings).
