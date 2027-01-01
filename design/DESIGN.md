# CodeHUD design spec

## Status

| Field | Value |
|---|---|
| State | Locked |
| Locked on | 2026-12-11; changed 2026-12-28 (M0.12, the in-game overlay, D042-D062), 2026-12-29 (M2.2, the connection's states, D063-D066), 2026-12-29 (M2.4, stick thresholds, D067-D068), 2026-12-30 (M3.2, the keyboard summon and the bundle and tray strings, D069-D071), 2026-12-30 (M4.1a, type scaling, reduced motion and Jelly orbit's look as tokens, icon and font files, D072-D077), 2026-12-31 (M4.1, glass kept inside games, D078-D087), 2026-12-31 (M4.2a, window control values, the Select's open list, controller repeat in windows, window icons and corner names, D088-D093), 2026-12-31 (M4.2b, the Select's caret, the scroll bar, cancelling a remap, focus on read-only window parts and two strings, D094-D099), 2027-01-01 (M4.2c, the dashed outline, D100-D101), 2027-01-01 (M4.3, the text field and the composer: selection, composing text, direction, the caret, growth, the microphone not allowed, D102-D110) and 2027-01-01 (M4.4, the window shell: the title bar, window sizes, sections that scroll, the HUD size range, the windows' type, contrast and motion, D111-D118) |
| Skill version | 1.0.0 |
| Produced by | wizard mode on Claude Code, with every option shown on a Claude Design canvas; change mode for M0.12, M2.2, M2.4, M3.2, M4.1a, M4.1's in-game glass, M4.2a, M4.2b, M4.2c, M4.3 and M4.4 |
| Decision log | `design/_archive/decision-log.yaml` (118 records, 67 active) |
| Visual reference | The design canvas: https://claude.ai/artifact/QVq4H7kJqBG3TC7GP25v5K (every option board and the eight interactive prototypes; board sources copied to `design/_archive/previews/`); M2.4's stick boards 18-20: https://claude.ai/artifact/DF8uGvsK362weTcvqzcAjv; M4.2a's and M4.2b's window controls in light and dark: https://claude.ai/artifact/5YZeskYMduqnSbjaqxKF8w; M4.3's text field and composer, six boards: https://claude.ai/artifact/ETeSauNGXr7qgrKjyoPzpY; M4.4's window shell, six boards: https://claude.ai/artifact/5q7Bk4QS6zF68pTKVdAj9y |

Load before designing or building anything in this project:

- Tokens: `design/tokens/tokens.json` (light windows), `design/tokens/tokens.dark.json` (dark windows and the HUD, always), `design/tokens/tokens.hc.json` and `tokens.hc.light.json` (high contrast), `design/tokens/tokens.css` (generated) and `design/tokens/tokens.a11y.css` (high contrast, reduced transparency and reduced motion, hand-written)
- Designs: `design/designs/*.json`, one per design; each overrides the shared tokens for type, corners, depth and icon weight
- Strings: `design/content/strings.en.json`, every interface string in the chosen voice
- App icon: `design/assets/app-icon/` (1024 default and dark, foreground layer, mono, small, unplated, tray templates)
- Icons: `design/assets/icons/phosphor/`, the 24 icons the specs use in thin, regular, bold, fill and duotone, from Phosphor core v2.0.8 with its MIT license (D076; caret-down added from the same release, D094)
- Fonts: `design/assets/fonts/`, Outfit, Sono and the six Noto fallback faces with their OFL texts; the other designs' families come with those designs (D076)
- Rules in force: `design/references/rules-hard-floor.md`, `rules-anti-slop.md`, `rules-critique.md`, `accessibility.md`
- In-scope knowledge: `design/references/ux-writing.md`, `platforms.md`, `patterns-ai.md`, `i18n-and-rtl.md`, `app-icons-and-favicons.md`
- Chosen modules: `design/references/catalog-*.md` (a11y.aa-plus, color.semantic-data, depth.platform-glass, depth.tonal-ring, depth.soft-layered, disclosure.balanced, font.* (seven), handoff.code-first, icons.phosphor, layout.calm, motion.c-friendly, voice.plain) and `design/references/project-modules.md` (nine fonts and six screen layouts that the skill catalogs do not hold)

Precedence: the user's brief, then this spec, then the skill defaults. The hard floor is not waivable.

## Brief

- Subject: CodeHUD, a desktop overlay that sits in a screen corner and shows every running Claude Code chat: running (grey), needs an answer (orange, answerable in place), done with a result (blue).
- Audience: developers running several Claude Code chats at once; expert.
- Single job: when a chat needs me, see it and answer it wherever I am, so the work never stalls.
- Platforms and stack: macOS, Windows and Linux; Rust, winit with per-OS overlay code, wgpu (Metal, DX12, Vulkan) and an own shape and metaball renderer; designs as Rust modules plus runtime-loaded WGSL; one custom component kit for the HUD and the Setup and Settings windows, with AccessKit for screen readers. Units are logical px.
- Register: product UI shaped like a game HUD; used over games, over work apps, from a couch on a TV and on a second monitor.
- Input: game controller first (right stick: hold, aim, release), keyboard, mouse as fallback in the tray and windows.
- Constraints: WCAG 2.2 AA plus focus appearance (2.4.13) and a motion-off switch; English, ready for translation, no right-to-left; no regulated domain.
- Framing (S1): answer from anywhere; activation event: the first answer sent from the HUD. Metrics: time from needs-answer to answered; share of answers given from the HUD without switching windows.

### Assumptions

| Assumption | Why it was assumed | Confirmed |
|---|---|---|
| The job and audience wording in S1 | Recorded from the brief; not corrected | Not corrected |
| Default corner is bottom right | Used in the S20 screens; no stage asked | No |
| Hold-to-confirm takes 600 ms | Starting value at S20, to tune in testing | No |
| Keyboard summon is Control+Shift+Space | Picked at M3.2 (D069), replacing the Control+Option+Space placeholder, which is macOS's own input-source shortcut (M0.10); remappable in Settings; clashes on Windows and Linux to recheck in M6.1 and M7.1 | Yes (M3.2, D069) |
| The exact change Setup makes to Claude Code's settings | Set by M2.2: one CodeHUD entry on each of 9 hook events in `~/.claude/settings.json`, exec form with `"args": []`; the hook path in the specs is a sample until packaging (M9.1) | Yes (M2.2, D063) |
| Backup sound and rumble values (`backup-cue.*`) | Starting values at S16 (D059), to tune in M7.5 | No |
| A held D-pad or stick in the windows steps again after 400 ms, then every 120 ms | Picked at M4.2a (D090) as starting values, like the stick values | No: tune with a real controller |
| Stick values: dead zone 0.30, outer ring at 0.90 (back to the fan under 0.80), release grace 60 ms | Picked at M2.4 (D067) from M0.5's click noise; the order of R3's release and the stick's spring-back was never measured, so the grace is a starting value to tune with a real controller in M3.2 | No |
| The Xbox Game Bar widget can host the HUD | Researched in M0.9, not built; its place in the backup order is a design, not a proven path | No: royal-pc runs decide |
| Setup's 600 px height fits its tallest step | Estimated at M4.4 (D112) from the Connect step in the spec's fonts: margins, steps row, title, two-line intro, the 14-line change box with its name and note, buttons | No: checked when M5.6 builds the steps |

## Decisions

Generated from the decision log; one row per active record. Superseded records stay in the archive.

| Stage | Decision | Value | Reason | Door | Decided by | Date |
|---|---|---|---|---|---|---|
| S0 | Intake | brief | Four contexts, three platforms, English, controller and keyboard | two-way | user | 2026-12-10 |
| S1 | Product framing | frame.answer-from-anywhere | The brief names one job and one audience | one-way | auto | 2026-12-11 |
| S2 | Platform and stack | stack.native-wgpu-renderer (fallback Bevy) | Lightest beside a running game; full shader control for the designs | one-way | user | 2026-12-11 |
| S3 | Accessibility | a11y.aa-plus | Unknown backgrounds, controller focus and heavy motion need focus appearance and motion off | one-way | user | 2026-12-11 |
| S4 | Scope | scope.balanced plus the in-game layer: drawing inside games, the opt-in, exclusions, anti-cheat protection and the backup all in version 1; per game: include or exclude, corner, size, backup kind, opener, quiet mode | Everything the user asked for in version 1, tuned where players need it; including anti-cheat games stays in the Settings window | one-way | user (D042) | 2026-12-28 |
| S5 | Core flow | flow.hold-aim-release, unchanged inside included games (input captured) | The user's own gesture; face buttons stay with the game | two-way | user, kept after D042 (D043) | 2026-12-28 |
| S5 | Free reply | Other item in every option set: voice first on a gamepad, typing on a keyboard; typed inside the game too | User request | two-way | user, kept after D042 (D044) | 2026-12-28 |
| S5 | Choosing games in Setup | A fourth step, Games: inside or outside, neither picked; Linux then asks for input capture | Its own consent, after the HUD has been seen working | two-way | user (D045) | 2026-12-28 |
| S5 | Answering from the backup | Hold View, oldest question first; spoken answers while aiming; releasing View sends | No R3 press reaches the game; one question at a time suits answering by ear | two-way | user (D046) | 2026-12-28 |
| S5 | Stick thresholds | Dead zone 0.30 of full tilt (readings clamped to 1); the outer ring at 0.90, back to the fan under 0.80; a release up to 60 ms after the stick sprang back keeps its aim; a tilt held when the opener goes down aims nothing until it passes through the dead zone | Above every R3 click reading in M0.5; the outer ring only at full tilt, without flicker at the line; fast flicks keep their aim | two-way | user (D067) | 2026-12-29 |
| S5 | Keyboard summon | Control+Shift+Space on every system, remappable | None of Apple's Space shortcuts; no Option, so it types nothing and leaves VoiceOver's keys alone; JetBrains and VS Code use it inside the editor | two-way | user (D069) | 2026-12-30 |
| S5 | Repeat in the windows | A held D-pad or stick steps once, again after 400 ms, then every 120 ms (`timing.repeat-*`); keys keep the system's repeat | A held controller steps the way a held key already does | two-way | user (D090) | 2026-12-31 |
| S6 | Navigation | Chats-only ring; Settings on the top face button (X on Nintendo); Cmd or Ctrl comma; with a game in front the settings ring knows the game; Games section after Controls; a game section in the tray | One level, values change in place; a covered minimap is fixed without leaving the game | one-way | user (D047) | 2026-12-28 |
| S6 | Button glyphs | Follow the device in use: keyboard, Xbox, PlayStation, Nintendo; View joins as the backup opener | User request | two-way | user, kept after D042 (D048) | 2026-12-28 |
| S7 | Key screens, round 1 | at rest badge and ticker; answering card with context; result reading panel; drawn inside games too | Name the question, never approve blind, read without leaving the game | two-way | user, kept after D042 (D049) | 2026-12-28 |
| S7 | Key screens, round 2 | setup window (now four steps); live reading panel for peeking; sidebar Settings window (now eight sections) | Transparent first run, one reading panel, room for the gallery and remapping | two-way | user, kept after D042 (D050) | 2026-12-28 |
| S7 | Key screens, round 3 | Games step with two choice cards; Games section as one list that opens in place; anti-cheat dialog with the safe answer first | A clear choice, one list, a warning that defaults to safe | two-way | user (D051) | 2026-12-28 |
| S7 | Key screens, round 4 | per-system steps in the game's row; backup chosen by itself (corner, Game Bar, second display, speech); the desktop corner and size in games unless the game has its own; Linux udev rule from the package; GNOME XWayland backup corner | Steps and reasons where the game is; one corner model everywhere | two-way | user (D052) | 2026-12-28 |
| S7 | Key screens, round 5 | the Connect step's states in the change box (not valid JSON, file changed, blocked by policy, out of date, already connected); Disconnect in place in Settings › Connection, the change shown first | One layout for every state; the way out shows its change like the way in | two-way | user, kept after D078 (D080) | 2026-12-31 |
| S8 | Disclosure | disclosure.balanced | Every action one tilt away; slow path teaches the flick | two-way | user, kept after D042 (D053) | 2026-12-28 |
| S9 | Style direction | Eight designs: Jelly orbit (default, fan, firm wobble), Half pie, Hive, Orbits, Bezel, Radar lock, Tactical HUD, Console panel | The user took the radial family and kept the two panel designs | two-way | user | 2026-12-11 |
| S10 | Color | color.semantic-data, signal status | Color for status only, bright enough over any game | two-way | user | 2026-12-11 |
| S10 | Selected text | inverse: `color.selection.fill` (the text color) behind the letters in `color.selection.text` (fg.inverse), in the composer's field and the copy field; the HUD takes the dark values | The only option that passes every pair in every theme, with no new color | two-way | user (D102) | 2027-01-01 |
| S11 | Typography | type.per-design-kits, 16 OFL families | Each design keeps its type; trade-offs designed out | two-way | user | 2026-12-11 |
| S11 | Direction of a typed line | each line takes its direction from its first Persian or English letter (Unicode's rule); a right-to-left line lines up on the right; an empty field keeps its caret on the left; the reply is sent as typed | A line never flips while you type | two-way | user (D104) | 2027-01-01 |
| S12 | Density | layout.calm, Comfortable with a Compact setting; the same inside games, sized by the display | Readable mid-game; one footprint across designs | two-way | user, kept after D042 (D054) | 2026-12-28 |
| S13 | Radius and depth | Per design: glass, tone and rings, soft shadows with or without bevel; glass by default; glass inside a game's frame too, over the in-game component's blur of the game, the tone recipe only where it cannot read the frame | Depth follows each design; the glass stays in games, with no solid block | two-way | user (D078) | 2026-12-31 |
| S14 | Icons | icons.phosphor, one weight per design | One licensed set, a voice per design | two-way | user | 2026-12-11 |
| S14 | Icons in the windows | Phosphor fill in Setup and Settings, whatever the HUD's design | The specs draw fill; solid glyphs read at 16 px; the windows don't change when the gallery switches designs | two-way | user (D091) | 2026-12-31 |
| S14 | The Select's caret | Phosphor caret-down, fill like every window icon, in fg.muted at icon.size.sm after the value | One icon set; a text "▾" depends on the font's coverage | two-way | user (D094) | 2026-12-31 |
| S14 | Imagery | Each game's own icon at 24 px in the Games list (a controller glyph when none is found); small flat drawn pictures on Setup's choice cards; none in the HUD | Games are told apart at a glance, from icons already on the computer | two-way | user (D056) | 2026-12-28 |
| S15 | Motion | motion.c-friendly, firm springs and per-design signature moves | The firm jelly as one spring for the HUD | two-way | user, kept after D042 (D057) | 2026-12-28 |
| S15 | Caret | blinks 530 ms on, 530 ms off (`timing.caret-blink`); each key or move shows it and starts again; stays on after 5 s with no key (`timing.caret-rest`); still under reduced motion and motion off | Found in one glance over a game, and stops inside WCAG 2.2.2's 5 s | two-way | user (D105) | 2027-01-01 |
| S16 | Components | components.custom-kit-on-own-renderer, plus eight parts for games; the kit draws the anti-cheat dialog | One kit keeps every design's look, the warning included | one-way | user, kept after D078 (D079) | 2026-12-31 |
| S16 | Window control values | the sheet's literal values as tokens: aimed 1.04, pressed 0.96, thumb pressed 1.15, the spinner's turn, the primary hover color, switch, segment, slider, tile, sidebar item, banner, preview box, game row, choice card and dialog sizes | The kit takes every value from the tokens | two-way | auto (D088) | 2026-12-31 |
| S16 | The Select's open list | the corners float under the field, which stays put; the current one is semibold with a check; up and down move, Return or A picks, Escape or B closes | A list screen readers know; the rows below stay still | two-way | user (D089) | 2026-12-31 |
| S16 | Change preview box | removed lines start with - in the danger text color, added with + in done blue; the whole diff scrolls inside the box after 14 lines, and the box takes focus | The exact change stays readable and complete | two-way | user, kept after D078 (D081) | 2026-12-31 |
| S16 | Scroll bar | a thin bar at the right of a scrolling box (`size.scrollbar.*`: 4 px, 2 px in, at least 24 px long; fg.subtle, radius full); it shows while the pointer is over the box, while it has focus and while it scrolls, stays `timing.scrollbar-linger` (800 ms) after scrolling stops, then fades with the effects spring; a drag moves it | Says there is more without a bar that is always there | two-way | user (D095) | 2026-12-31 |
| S16 | Cancelling a remap | while the remap field waits, Escape or the controller's back button cancels and keeps the binding, and so does a click outside; so neither can be bound | Both already mean Back in every window | two-way | user (D096) | 2026-12-31 |
| S16 | Read-only window parts | setup steps, status banners and the change preview box take keyboard focus (Tab) but not the controller's aim or a pointer-over look; the preview scrolls with the arrows, Page Up and Page Down, Home and End, and the wheel; a banner's own button is a control like any other | As the sheet draws them; someone on a controller still connects without scrolling the diff | two-way | user (D097) | 2026-12-31 |
| S16 | Dashed outline | a thin dashed outline, as on the Needs a step chip: dashes `border.dash.length` (3 px) long with gaps from `border.dash.gap` (2 px), fitted so each side or quarter holds a whole number of dashes | What a browser draws for the sheet's `1px dashed`, measured in the browser pane | two-way | auto (D100) | 2027-01-01 |
| S16 | Text being composed | a thin underline (`border.composition.width`, 1 px) under all the text an input method is composing and a thick one (`border.composition.converting-width`, 2 px) under the part being converted, in the text color, `border.composition.offset` (4 px) below the baseline; the system draws its own candidate list beside the caret | The mark Japanese, Chinese and Korean typists already read | two-way | user (D103) | 2027-01-01 |
| S16 | Long replies and new lines | the composer's field grows a line at a time up to `size.composer.max-lines` (5), then scrolls inside with the thin scroll bar (D095); Return sends, Shift+Return starts a new line | The plate never grows past a known size over the game | two-way | user (D106) | 2027-01-01 |
| S16 | Microphone not allowed | the Say it chip disabled with `composer.micDenied` under it; Settings › Voice shows an error banner with "Open microphone settings", which opens the system's microphone page where one exists | A refused microphone gives only silence; the fix waits in the window made for mouse work | two-way | user (D107) | 2027-01-01 |
| S16 | Caret size | `size.caret.width` 2 px, `size.caret.height` 1.2 times the font size, in the text color | The sheet's caret, as tokens | two-way | auto (D109) | 2027-01-01 |
| S17 | Copy voice | voice.plain; 94 strings for games; the tray says "Show CodeHUD inside {game}" | Short full sentences that still say how to recover; a setting names its on state | two-way | user (D060) | 2026-12-28 |
| S17 | Copy for the connection | 18 strings; the way out is "Disconnect CodeHUD" | The opposite of Setup's Connect step | two-way | user, kept after D078 (D082) | 2026-12-31 |
| S17 | Corner names | "Top left", "Top right", "Bottom left", "Bottom right" as `settings.corner.*`; the unused `settings.corner.value` removed | One string per corner, named like the density values | two-way | user (D092) | 2026-12-31 |
| S17 | Size value and hold marker | `settings.size.value` "{percent}%" and `settings.controls.hold` "Hold"; the remap field's sample reads ⌃⇧ Space (D069) | No number joined to a symbol in code; the sheet's words become strings | two-way | auto (D098) | 2026-12-31 |
| S17 | Copy for the microphone not allowed | 3 strings: `composer.micDenied`, `settings.voice.micDenied`, `settings.voice.openMicSettings` | What happened and how to fix it, with no blame | two-way | user (D108) | 2027-01-01 |
| S17 | Copy for the app bundle and the tray icon | 4 strings: microphone and Automation usage text that names the benefit and the privacy fact; the tray icon reads "CodeHUD", or "CodeHUD, 2 chats need you" | Prompts people can say yes to knowingly; the needs-you state reaches screen readers as text | two-way | user, kept after D078 (D083) | 2026-12-31 |
| S18 | Data visualization | skipped | No charts; counts and timers are text | two-way | auto, kept after D042 (D058) | 2026-12-28 |
| S19 | Handoff | handoff.code-first | The repo is where the Rust build happens | two-way | user | 2026-12-11 |
| S20 | App icon | 20A jelly and drops: flat, two tones; hub, bridge and orange drop at 24 px and below; tray idle one circle, needs you hub, bridge and drop | Carries the default design and the needs-you state into the Dock and the tray | two-way | user, kept after D042 (D061) | 2026-12-28 |
| S10 | Jelly orbit's drop colors | the spec pages' token gradients for the hub, answer drops and settings drops; the prototype's exact stops only for the status-colored chat drops and the gloss | The spec decides what it shows; the prototype fills what it never shows | two-way | user, kept after D078 (D085) | 2026-12-31 |
| S11 | Type scaling tokens | reference x-height 0.5 and a 6.5 px floor as tokens; only Latin-type fallback faces (Noto Sans, Noto Sans Mono) scale by their own x-height | x-height means something only for scripts that have one, so Persian keeps the size of the Latin beside it | two-way | user (D072) | 2026-12-30 |
| S13 | Jelly orbit's shape | the prototype's goo blend, three nubs and shadow, in slots; one rim on the merged outline | Scales with density and couch; reads over any background | two-way | user, kept after D078 (D086) | 2026-12-31 |
| S14 | Icon and font files | Phosphor core v2.0.8 (23 icons, five weights) and the eight M0.6 fonts in `design/assets/` | Real files from a pinned release; only the faces built designs need | two-way | user (D076) | 2026-12-30 |
| S15 | Reduced motion and transparency tokens | `motion.reduced.*`, `motion.off.*`, `hud.glass.fallback.*`, the values of `tokens.a11y.css` | The renderer reads them like every other value | two-way | auto, kept after D078 (D084) | 2026-12-31 |
| S7 | Title bar of the windows | the system's own title bar, window buttons and title (`setup.title`, `settings.title`); windows.html's 32 px bar stands for it | Moving, snapping, window menus and the screen reader's title work as everywhere on each system, and the bar follows the system's theme | two-way | user (D111) | 2027-01-01 |
| S7 | Window sizes | both windows open 600 px tall under the title bar (`size.window.height`); Setup stays 560 by 600 on every step; Settings opens 720 by 600 and resizes down to 720 by 340 (`size.window.settings-min-height`) | Setup's buttons stay put through the steps; Settings opens tall enough for Connection's change box | two-way | user (D112) | 2027-01-01 |
| S7 | Sections taller than the window | the Settings section scrolls beside the sidebar, its title with it, with the thin scroll bar (D095); moving to a control out of view scrolls it in with the window margin around it | One scroll area; the other sections stay one step away | two-way | user (D113) | 2027-01-01 |
| S12 | HUD size range | 100% to 150% in steps of 10 (`scale.hud-size.*`), the default at the slider's start; couch size multiplies on top | At 100% the 13 px text already sits on the x-height floor, so plates and text scale together only at 100% and above | two-way | user (D114) | 2027-01-01 |
| S11 | Type in the windows | Jelly orbit's kit (Outfit, Sono) in the Setup and Settings windows whatever the HUD's design; it loads for them | The windows read the same under every design, as with the icons (D091) | two-way | user (D115) | 2027-01-01 |
| S10 | High contrast in the windows | the windows follow the system: light or dark, and the system's increased contrast picks high contrast light or dark; the High contrast setting is the HUD's | Keeps the windows following the system; the setting's hint describes the HUD | two-way | user (D116) | 2027-01-01 |
| S15 | The system's Reduce motion | counts as at least Reduced, in the windows now and the HUD from M5.1; the Motion setting can still pick Off | The hard floor honors the system's reduced-motion preference | two-way | auto (D117) | 2027-01-01 |
| S20 | Lock | locked again after M4.4's window shell | Checks run and passed; see Accessibility | n/a | user (D118) | 2027-01-01 |

"Kept after D012": D012 replaced D002 to add the two panel designs; the records that depended on D002 were re-recorded unchanged. "Kept after D042": M0.12 changed the scope (S4) to add the in-game overlay; the stages downstream of it were rerun and kept, with in-game notes in their values. Overrides the user waived by name: none.

## Foundations

Values live in `design/tokens/`; this section explains them. The HUD always renders with the dark values; the Setup and Settings windows follow the system: light or dark, and the system's increased contrast picks high contrast light or dark, live while a window is open (D116). The High contrast setting turns only the HUD to high contrast.

### Color

| Role token | Light | Dark | Use | Contrast |
|---|---|---|---|---|
| `color.bg.default` | #f6f7f9 | #101218 | Window background | fg.default 16.74:1 light, 17.00:1 dark |
| `color.surface.default` | #ffffff | #181b22 | Window panels | fg.default passes 4.5:1 on every surface |
| `hud.plate.color` | n/a | #101218 | Every HUD plate, under each depth recipe | text 17.00:1; secondary 9.78:1; secondary on glass over white 6.31:1 |
| `color.fg.default` | #14171d | #f2f4f8 | Primary text | see above |
| `color.fg.muted` | #5b6472 | #b4bcc8 | Secondary text | 5.98:1 light, 9.78:1 dark |
| `color.fg.subtle` | #5f6876 | #a0a8b5 | Hints | 5.63:1 light, 7.81:1 dark, 5.05:1 on glass over white |
| `color.border.default` | #5f6876 | #6f7888 | Control outlines | 5.63:1 light, 4.21:1 dark (3:1 needed) |
| `color.border.rim` | #0b0d12 | #0b0d12 | 2px rim on every status mark and plate | 19.43:1 on white |
| `color.status.needs` | fg #b4520f | fg #ffb37f; mark #ff9a4d | Needs an answer | 5.05:1 light, 10.70:1 dark |
| `color.status.running` | fg #5b6472 | fg #aab2bf | Running | 5.98:1 light, 8.76:1 dark |
| `color.status.done` | fg #1d62b8 | fg #8cc4ff; mark #5aa6f5 | Done with a result | 6.01:1 light, 10.21:1 dark |
| `color.status.danger` | fg #c42b2b | fg #ff9b9b; mark #ff6b6b | Errors, interrupt, destructive holds | 5.63:1 light, 9.28:1 dark |
| `color.accent` | fg #6b49d6 | fg #c9bcff; mark #a691f5 | Settings only | 5.92:1 light, 10.81:1 dark |
| `color.selection.fill`, `.text` | #14171d behind #f2f4f8 | #f2f4f8 behind #14171d | Selected text in a field (D102) | text 16.30:1 light and dark; fill 14.75:1 on the light sunken box, 17.65:1 on the dark one and the HUD field |

High contrast (`tokens.hc.json`, `tokens.hc.light.json`): black plates, white text, 3px rims, no glass. All 71 semantic pairs measured with `contrast.py` pass WCAG AA (text 4.5:1, marks and outlines 3:1).

### Type, space, shape, motion

- Type: one kit per design, three roles (text, display, code); the default design uses Outfit and Sono. Roles `type.display`, `type.headline`, `type.title`, `type.body`, `type.label`, `type.caption`, `type.code`. Sizes are reference sizes at a 0.5 x-height (13, 15, 17, 20, 26, 32); the renderer scales each face by 0.5 divided by its measured x-height, with a 6.5px x-height floor (`font.xheight.reference`, `font.xheight.floor`, D072). Identifiers always in the code font, ligatures off. One fallback chain: bundled Noto Sans for Latin, Greek, Cyrillic, Arabic, Hebrew, Devanagari and Thai, then the system's Chinese, Japanese and Korean fonts (Heiti SC, Hiragino Sans, Apple SD Gothic Neo on macOS; the system's preferred languages pick Chinese or Japanese Han forms). Of the fallback faces only Noto Sans and Noto Sans Mono scale by their own x-height (`font.xheight.fallback.*`); the others take the size of the text around them (D072). x-heights are measured at the top of the x glyph's outline at weight 400. Only the active design's fonts load, plus Jelly orbit's Outfit and Sono for the Setup and Settings windows, which use that kit whatever the HUD's design (D115).
- Space: ramp 0, 2, 4, 6, 8, 12, 16, 24, 32, 48, 64; semantic `space.inset|stack|inline|gap.*`. Density Comfortable (card padding 16, gap 8, answers 32, ring radius 180, slots 48) or Compact (12, 6, 28, 150, 40); couch scale 1.5 multiplies every HUD size. The HUD size setting runs from 100% to 150% in steps of 10 (`scale.hud-size.*`, D114), so the 13 px roles never go under the x-height floor.
- Windows (D111-D113): the system's own title bar. Both windows open `size.window.height` (600 px) tall under it; Setup stays `size.window.setup-width` (560) by 600 on every step, its buttons at the bottom right; Settings opens at `size.window.settings-min-width` (720) by 600 and resizes down to `size.window.settings-min-height` (340). A section taller than the window scrolls beside the sidebar, its title with it, with the thin scroll bar (D095); moving to a control out of view scrolls it in with `space.layout.window-margin` around it.
- Radius and depth: per design (see `design/designs/`). Glass at 0.85 opacity with a 16px blur, never below 0.85, never glass on glass, upper layers solid; falls back to the 0.97 tone recipe without system blur, with reduce transparency, with high contrast or with the Solid panels setting (`hud.glass.fallback.*`, D073). Inside a game the HUD is drawn into the game's own frame, which has no system blur, so CodeHUD's in-game component blurs the game's frame under each plate itself (`hud.glass.blur`, through a mask the renderer sends with the plate) and glass designs keep their glass there; they use the tone recipe in a game only where the component cannot read the frame (a game on another adapter, the CPU copy), and under the fallbacks above; the backup corner window over a game keeps system glass (D078). Nested corners: inner equals outer minus padding. Corner sizes in use in the default design and the windows: 4 (nested), 8, 20 and full. Focus: 2px ring, 2px offset, dark halo.
- Icons: Phosphor, currentColor, 24px grid; weight per design (Radar lock thin; Orbits, Bezel, Console panel regular; Hive, Tactical HUD bold; Jelly orbit fill; Half pie duotone). Sizes `icon.size.sm|md|lg|xl` (16, 20, 24, 32). The Setup and Settings windows always use fill, whatever the HUD's design (D091). Files: `design/assets/icons/phosphor/<weight>/`, Phosphor core v2.0.8 (D076); an icon new to the specs is copied there from the same release. Imagery: none in the HUD.
- Motion: one spring for position and scale (damping 0.75, stiffness 438.65, 382 ms, 2.84% overshoot) and one for color and opacity (damping 1, 279 ms); stagger 35 ms; aimed answer scale 1.3; per-design signature moves. Window controls (D088): aimed 1.04 with a focus-width outline, pressed 0.96, the slider's thumb 1.15 while pressed (`motion.control.*`); the working spinner turns once a second (`motion.spin`) and holds still under reduced motion and motion off. Stick aiming animates, keyboard aiming is instant. Reduced motion: every move becomes a 160 ms fade (`motion.duration.reduced`, `motion.reduced.*`). Motion off: no motion (`motion.off.*`, D073). The system's Reduce motion counts as at least Reduced; the Motion setting can still pick Off (D117). Each spring ends at its token's settle time: 382 ms is where the spatial spring stays within 0.1% of its target, 279 ms where the effects spring stays within 2%. Looping motion calms after 10 s and stops in quiet mode. Only transform and opacity animate.
- Stick (D067): aiming reads the right stick as a share of full tilt, clamped to 1. Below `stick.dead-zone` (0.30) it is centered: nothing is aimed and a release cancels or goes back; a tilt already held when the opener goes down aims nothing until it passes through the dead zone. At `stick.outer-ring` (0.90) the aim moves to the outer ring of chats 9 to 16 and falls back to the fan below `stick.outer-ring-exit` (0.80). A release within `timing.release-grace` (60 ms) of the stick reaching center keeps the last aim, so fast flicks are not lost. In the Setup and Settings windows a held D-pad or stick steps once, again after `timing.repeat-delay` (400 ms), then every `timing.repeat-interval` (120 ms); keys keep the system's own repeat (D090).
- Backup cues (D046, D059): sound and rumble where nothing may be drawn, from `backup-cue.*` in the tokens: a chat needs you (one 400 ms pulse, strong), aim moves (20 ms, light), holding to confirm (a light pulse every 150 ms), sent (two 60 ms pulses 80 ms apart), taken back (one 60 ms pulse), not sent (three 40 ms pulses 60 ms apart). Starting values, to tune in M7.5. Rumble follows the Rumble setting; sounds follow the system volume.
- In games (D052, D054): the HUD uses the desktop corner and size unless the game has its own, kept 24 px inside the game's edges; sizes follow the display, not the game's render size; density and couch size apply as everywhere.
- Text fields (D102-D106, D109): selected text is the text color behind letters in the inverse color (`color.selection.*`). Text an input method is composing has a 1 px underline, and the part being converted a 2 px one, 4 px below the baseline in the text color (`border.composition.*`); the system's candidate list sits beside the caret. Each typed line takes its direction from its first Persian or English letter; a right-to-left line lines up on the right, and the interface stays left to right. The caret is 2 px by 1.2 times the font size (`size.caret.*`) and blinks 530 ms on and off, starting again with each key or move and stopping after 5 s (`timing.caret-*`); it never blinks under reduced motion or motion off. The composer's field grows to 5 lines, then scrolls (`size.composer.max-lines`); Return sends and Shift+Return starts a new line.

## Components

Foundation: components.custom-kit-on-own-renderer, with AccessKit. Size ladder: Compact 28, default 32, couch 48. Field style: per design. Sheet: `design/components/components.html`.

| Component | Variants | Sizes | States built | Location |
|---|---|---|---|---|
| Hub | per design | slot size | default, aimed, focused, disabled (offline), working, error, done | components.html, HUD |
| Chat drop | needs, running, done | slot size | default, aimed, focused, working, error, done | components.html, HUD |
| Answer item | a drop with its number (the number key) or an icon (Later, Other, Open in terminal, Try again), label set outward from the hub | slot 40, 48, couch 72 | all nine | components.html, HUD |
| Question card | question, permission | card padding by density | default, focused, working, error, done | components.html, HUD |
| Ticker | needs, done, offline, backup line (once per game, D049) | label size | default, pointer over, focused, pressed, error, done | components.html, HUD |
| Toast with Undo | sent | label size | default, pointer over, focused, pressed, disabled (window passed), working, error, done | components.html, HUD |
| Other composer | voice, typing; selected text (D102), composing text (D103), right-to-left lines (D104), five lines then scrolling (D106), the microphone not allowed (D107) | card | all but pressed | components.html, HUD |
| Reading panel | result, live output | panel | default, focused, working, error, done | components.html, HUD |
| Hint bar | keyboard, Xbox, PlayStation, Nintendo; backup: View, Hold to answer (D048) | label size | default, disabled | components.html, HUD |
| Settings ring item | value cycling; the game in front (first, Inside or Backup, D047); per-game items read "For {game}" | 28, 32, couch | default, aimed, focused, pressed, disabled, done | components.html, HUD |
| Hold to confirm | always allow, interrupt, archive; progress shown as a ring on the aimed drop | 28, 32, couch | all nine | components.html, HUD |
| Button | primary, secondary, danger (Include anyway, D059) | 32 | all nine | components.html, windows |
| Switch | on, off | 24 high | default, pointer over, aimed, focused, pressed, disabled, done | components.html, windows |
| Segmented control | density, motion | 28 segments | default, pointer over, aimed, focused, pressed, disabled, done | components.html, windows |
| Select | corner; open, a list under the field with the current corner checked (D089); a caret-down after the value (D094) | 32 | default, pointer over, aimed, focused, pressed, done | components.html, windows |
| Size slider | HUD size, 100% to 150% in steps of 10 (D114) | 24 target | default, pointer over, aimed, focused, pressed, disabled, done | components.html, windows |
| Design gallery tile | eight designs | 150 wide | all but disabled | components.html, windows |
| Button remap field | per action; Escape, the back button or a click outside cancels the wait (D096) | 32 | default, pointer over, aimed, focused, pressed, working (waiting), error (clash), done | components.html, windows |
| Setup steps | four steps: find, connect, try, games (D045); keyboard focus only (D097) | label size | default, focused, working, error, done | components.html, windows |
| Change preview box | settings diff: + added and - removed lines (danger text, D064), the backup line; about 14 lines show and the rest scrolls, the box takes focus; error state for a file CodeHUD can't change (D063); a scroll bar (D095); keyboard focus only (D097) | fluid, 480 max | default, focused, error, done | components.html, windows |
| Status banner | info, error, done; Linux input permission with its action (D052); the settings file changed after the preview (D063); the microphone not allowed, with Open microphone settings (D107); keyboard focus only, its button a control (D097) | fluid | default, focused, working, error, done | components.html, windows |
| Sidebar item | eight sections, Games after Controls (D047) | 32 | default, pointer over, aimed, focused, pressed, done (current) | components.html, windows |
| Choice card | inside, outside (Setup step 4, D051) | 180 wide | default, pointer over, aimed, focused, pressed, done (picked) | components.html, windows |
| Game row | closed, open with per-game settings, with a step, can't draw inside (D051, D052) | 48 high | default, pointer over, aimed, focused, pressed, disabled, working, error, done | components.html, windows |
| Game state chip | inside, backup, anti-cheat (danger), can't draw inside, needs a step | 24 high | static | components.html, windows |
| Game icon | the game's own, controller fallback (D056) | 24 | static | components.html, windows |
| Copy field | the launch option (D052); its value can be selected, shown in the error state (D102) | 32 | default, pointer over, aimed, focused, pressed, error, done | components.html, windows |
| Step check | waiting, drawn inside, started without CodeHUD | label size | working, error, done | components.html, windows |
| Dialog | danger confirm over a scrim; alert role; safe button focused (D059) | 360 to 400 wide | default, focused | components.html, windows |

States are the kit's nine (D036): default, pointer over, aimed, focused, pressed, disabled, working, error, done. Aimed is the strongest highlight; a disabled item explains why when aimed; every state is marked by shape or icon as well as color. States that do not apply to a component are noted on the sheet with the reason.

## Patterns

- Navigation (S6): a chats-only ring, oldest waiting first, eight in the fan and chats 9 to 16 on an outer ring by full tilt; inside a chat, its answers and Other (answer depth 2). Settings: the top face button while the HUD is open, a violet ring of Quiet mode, Design, Corner and size, Controls and Rumble, values changing in place; the Settings window for mouse users. The top button passes to the game while the HUD is closed.
- Flow (S5): hold the right-stick button, aim, release on a chat to open it, click the stick on an answer to send. One commit point; a centered release cancels or goes back; Always allow, Interrupt and Archive need a hold (Allow once sends on the click); every sent answer can be undone for 2 s. Keyboard: Control+Shift+Space opens the HUD (D069), arrows or number keys, Return sends, Escape goes back, typing opens Other.
- Games (D042, D047): with a game in front, the settings ring's first item is the game (Inside or Backup), and Quiet mode, Corner and size and Controls set that game's own values, named with it; Design and Rumble stay global; backup kind is set in Settings › Games. Away from games the ring sets the defaults. Including an anti-cheat game happens only in the Settings window, after the dialog. The tray shows "Show CodeHUD inside {game}" and "{game} settings" for the game in front. Excluding a running game takes effect at once where CodeHUD can leave safely, otherwise at the next start; including takes effect at the next start where CodeHUD can't join a running game (macOS, Linux).
- Opt-in (D045): Setup step 4 asks once, neither answer picked; off until yes. Linux then asks for input capture (a packaged udev rule; an AppImage or tarball asks for the password once).
- Backup (D046, D052): wherever CodeHUD doesn't draw inside a game (opt-in off, excluded, anti-cheat, can't draw inside), it uses the best backup that shows, in order: the corner window where the system shows it over the game (GNOME through XWayland), the Xbox Game Bar widget in Windows exclusive full screen (provisional), a second display, then speech, sound and rumble. Backup kind per game overrides the order. Every press also reaches the game there, so the opener is View: hold it to open on the oldest waiting question, aim with the right stick (each answer is spoken, with a tick), release View to send; the 2 s undo is "Hold View to undo". Speech joins only when nothing can be drawn, or with Always speak questions on. One ticker line per game says why it runs on the backup.
- Disclosure (S8): each state shows its own ring. Waiting: answers, Other, Later. Running: Peek, Interrupt, Open in terminal, Other. Done: Read result, Open in terminal, Archive, Other. Other is always last and Open in terminal always third. The ring draws after 250 ms; a faster flick acts without drawing it; sending still needs the stick click; a one-time tip teaches flicks.

### Key screens

| Screen | Layout module | Path | Notes |
|---|---|---|---|
| At rest | screen.rest-badge-ticker | `design/screens/hud.html` | no chats, a chat needs you, connection lost |
| Answering | screen.answer-card-with-context | `design/screens/hud.html` | question, permission prompt, sent with Undo, send failed; Comfortable, Compact, couch, high contrast over white |
| Reading a result | screen.result-reading-panel | `design/screens/hud.html` | result; loading and error on the component sheet |
| Peeking | screen.peek-live-reading-panel | `design/screens/hud.html` | live output with Jump to newest |
| First run | screen.setup-window, screen.connect-states-in-box | `design/screens/windows.html` | found, not found, change preview, applying, apply failed, out of date, file changed, not valid JSON, blocked by policy, already connected, waiting for the test answer, done; light and dark (D063) |
| Settings | screen.settings-sidebar, screen.disconnect-in-place | `design/screens/windows.html` | General, Design gallery, Controls with a clash, Voice without a microphone, Voice with the microphone not allowed (D107), Connection lost, Connection connected, before disconnecting and disconnected (D063), Accessibility; light and dark |
| First run, Games step | screen.setup-games-choice-cards | `design/screens/windows.html` | nothing picked, Linux input capture, done; light and dark (D051) |
| Settings, Games | screen.games-one-list-in-place, screen.steps-in-game-row, screen.anticheat-dialog | `design/screens/windows.html` | the game in front open, a macOS step, the anti-cheat dialog, Linux without input capture; light and dark (D051, D052) |
| Settings ring in a game | screen.ingame-desktop-corner-per-game | `design/screens/hud.html` | the game first, per-game items, glass over the in-game blur (D047, D052, D078) |
| Backup | screen.backup-best-available | `design/screens/hud.html` | the corner window over an anti-cheat game, the backup ticker line, the View hint (D046, D052) |

The eight designs draw the HUD screens their own way; the canvas prototypes are the reference for each design's look.

### Scoped exceptions

| Where | What differs | Why | Logged as |
|---|---|---|---|
| Tactical HUD, Console panel | Not radial: rows and cards instead of a ring; same flow, Other item, glyphs and Settings button | The user kept the panel designs as selectable designs | D012 |
| Hive, Tactical HUD | Chamfered corners instead of round ones | Each design's shape language | D034 |
| Console panel | Dims the game behind a solid side panel (`color.bg.scrim`) | Its console-guide layout | D034 |
| Jelly orbit | Glossy, shaded drops and hub (a highlight gradient), against the anti-slop list's flat default; hub, nubs and drops merge like metaballs with one rim on the merged outline (`hud.jelly.*`). The prototype is the reference for the bridge; hud.html's tapered wedge is a static stand-in | The jelly look the user chose from the prototype; the app icon stays flat because it sits beside flat system icons | D012, D074, D075 |

## Content

- Voice: voice.plain. Formality neutral, enthusiasm low, reading grade 7 or lower, sentence case, at most one exclamation mark and never in errors.
- Tone map: no humor in errors, permissions, interrupts or anything destructive.
- Glossary: preferred terms chat, answer, needs you, done, running; for games: inside, outside, backup, anti-cheat, include, exclude (D060); avoided terms session, task, submit; "Claude Code" only in setup, connection and empty states; "Claude" when it is the actor ("Hold to stop Claude").
- Numbers and dates: the system's language and region; counts use ICU plurals (`badge.*` in the strings file); no string concatenation.
- Canonical strings, from `design/content/strings.en.json`:
  1. Button: "Make this change"
  2. Error: "Your reply wasn't sent. api-server stopped responding. Try again, or open it in the terminal."
  3. Empty state: "No chats right now. Start Claude Code in a terminal and your chats show up here."
  4. Confirmation: "Hold to always allow"
  5. Hint: "Settings opens once a chat is selected."
  6. Toast: "Sent to api-server." with "Undo"
  7. Permission request: "Allow Bash to run pnpm add jose?"
  8. Onboarding line: "CodeHUD reads your chats and sends your answers back. Here is the change it makes, before it makes it."
  9. Loading text: "Loading the result"
  10. Success message: "You're set. Answers you send from the corner go straight to Claude Code."
- Lint: `copy_lint.py` on all 255 strings (the file held 225 before M2.2, though this line said 223; 18 added in M2.2, 4 in M3.2; 4 added and 1 removed in M4.2a; 2 added in M4.2b; 3 added in M4.3), 0 errors, 0 warnings.
- System text (D070): the app bundle's Info.plist takes its microphone and Automation usage text from `bundle.microphoneUsage` and `bundle.automationUsage`; the tray icon's accessible name and tooltip are `tray.name`, or `tray.needsYou` with the number of chats that need you.

### Content needed

| Placeholder | Where it appears | Owner | Status |
|---|---|---|---|
| The exact change Setup makes to Claude Code's settings | Setup, Connect step; change preview box | M2.2 | Settled (D063): the specs show the real entry with a sample hook path |
| Where `codehud-hook` is installed on each system (the path the settings point at) | Change preview box, Settings › Connection | Packaging (M9.1) | Open; the specs show `/Applications/CodeHUD.app/Contents/MacOS/codehud-hook` as a sample |
| App icon production files: layered Icon Composer file for macOS, ICO 16 to 256 with unplated forms, Linux PNG set, tray PNGs, all exported from the SVG sources in `design/assets/app-icon/` | App bundle, tray | Build milestone for packaging | Open |
| Sample project names, questions and output in specs (api-server, web-app, Redis) | All spec pages | Sample data only; never shipped | Labelled sample |
| Sample game names in specs (Hades, Geometry Dash, Rocket League, Moonlight, Super Hexagon) and the grey sample game icon | Games screens and components | Sample data only; real names come from the user's own games | Labelled sample |
| The backup sounds: needs-you chime, soft tick, rising ticks, sent chime, undo chime, low tone | Backup (D046, D059) | The milestone that builds the backup (M7.5); license to check | Open |
| The Xbox Game Bar widget's own layout (the same HUD parts in Game Bar's panel) | Backup on Windows (D052) | M0.9 royal-pc runs, then M7.5 | Provisional |
| The step for games started outside Steam on macOS and Linux (the launch wrapper without Steam's launch options) | Settings › Games (D052) | M7.4 (macOS), M7.2 (Linux); strings and screen to design | Open |
| The built-in anti-cheat list and the names shown in `{antiCheat}` | Games rows, anti-cheat dialog | M1.3 (data file), M2.5 (policy) | Open |

Licenses to carry: Phosphor Icons (MIT, keep the notice; `design/assets/icons/phosphor/LICENSE`); all 16 interface fonts and the Noto fallback fonts (SIL Open Font License 1.1, keep the license text, do not sell the fonts alone, keep Reserved Font Names off modified versions; each family's `OFL.txt` beside it in `design/assets/fonts/`).

## Data visualization

Skipped (D039): CodeHUD shows no charts; counts and timers are text. If usage history or session statistics are added, rerun S18.

## Accessibility

- Level: a11y.aa-plus; floor WCAG 2.2 AA plus 2.4.13 focus appearance and 2.3.3 motion off; APCA advisory.
- Targets: 24px minimum for the mouse in the tray and windows; HUD targets are stick-aimed and scale with density and couch size.
- Focus: 2px ring at 2px offset with a dark halo (`focus.ring.*`); the aimed state is the strongest highlight.
- High-contrast theme: yes (`tokens.hc.json`, `tokens.hc.light.json`, `tokens.a11y.css`); reduced motion: every move becomes a 160 ms fade; motion off: no motion; reduced transparency: glass becomes the solid tone recipe.
- Screen readers: AccessKit on every platform; every icon-only control has a name; the tray icon's name carries the needs-you count (D070).
- Accepted exceptions: none.
- Checks run at lock: contrast on 71 semantic pairs (all pass); `lint_ui.py` on the component sheet and screens (0 errors, 0 warnings); `copy_lint.py` on 129 strings (0 errors, 0 warnings); renders of every page in headless Chrome; a separate evaluator over four rounds (final scores 4 of 5 on all six rubric axes, accepted); restraint pass (removed the glass saturation boost); `check_spec.py` (pass).
- Fixed during verification: dark tertiary text (4.15:1 on glass over white, now 5.05:1); the focus ring resolving to the light value inside dark sections (focus and icon aliases now repeat in every theme file).
- Checks run for M0.12 (2026-12-28): contrast on 31 new pairs (all pass; APCA advisory under Lc 60 on the danger button, 49.9, and the aimed settings ring item, 50.8); `copy_lint.py` on all 223 strings (0 errors, 0 warnings); `lint_ui.py` on the component sheet and both screen pages (0 errors, 0 warnings); `check_spec.py` (pass); every new frame and row looked at in the desktop app's browser pane, with the token values injected because the pane cannot load the pages' relative stylesheet. Fixed: the hint bar over the aimed label in the settings ring frame, switches shrinking in long setting rows, secondary buttons vanishing on sunken panels in the light theme. Not run: a separate evaluator and headless Chrome renders. Anti-cheat: the warning is a kit dialog with the alert role and the safe button focused; Escape and Return keep the game outside.
- Checks run for M2.2 (2026-12-29): contrast on 6 new pairs (removed, added and muted diff lines on the sunken box, light and dark; all pass, removed lines 4.63:1 light and 9.64:1 dark); `copy_lint.py` on all 243 strings (0 errors, 0 warnings); `lint_ui.py` on the component sheet and the windows page (0 errors, 0 warnings); `check_spec.py` (pass); every new frame looked at in the browser pane with the token values injected. Fixed: the change box and its buttons ran past the Settings window's right edge (the sidebar grid's content column now shrinks, and the box is at most the column's width). Not run: a separate evaluator and headless Chrome renders.
- Checks run for M2.4 (2026-12-29): `tokens_export.py` regenerated `tokens.css` (the only change: the four new tokens); `check_spec.py` (pass, 0 stale). No color, string, component or spec page changed, so contrast, `copy_lint.py` and `lint_ui.py` were not run. The three option boards were read through for fit (two faults on board 20 fixed: timelines wider than their cards, a legend row past the frame); not rendered or looked at in a browser.
- Checks run for M3.2 (2026-12-30): `copy_lint.py` on all 247 strings (0 errors, 0 warnings); `check_spec.py` (pass). No color, token, component or spec page changed, so contrast, `tokens_export.py` and `lint_ui.py` were not run; no board was drawn (the options were keys and text).
- Checks run for M4.1a (2026-12-30): `tokens_export.py` regenerated `tokens.css` (75 lines added, none changed: only the new tokens); `contrast.py` on Jelly orbit's status inks against their gradient stops: every ink passes 4.5:1 within the inner 60% of the gradient (5.18:1 to 7.70:1 at 60%; 11.62:1 to 14.11:1 on the highlights) and fails only at the shade stop on the rim (2.91:1 to 4.40:1), where no number or icon sits; the spec's colors pass on every stop: the hub icon in the needs text color 3.42:1 to 11.11:1 (3:1 needed), the answer ink 8.40:1 to 17.95:1, settings drops 9.15:1 and aimed 6.60:1; `check_spec.py` (pass); `cargo test -p codehud-theme` (11 unit, 22 generator). No string, component or spec page changed, so `copy_lint.py` and `lint_ui.py` were not run; no board was drawn. Open: the spec pages' inline shield-warning, picture-in-picture and microphone paths differ from Phosphor v2.0.8; high contrast keeps the jelly's gradients (no override decided).
- Checks run for M4.1's in-game glass (2026-12-31): `contrast.py` on the HUD text over 0.85 glass above a white game frame, the brightest a game can be (`#34363b`): muted text 6.31:1 and text 10.98:1, both passing and equal to the locked desktop measurement; `lint_ui.py` on the HUD screens page (0 errors, 0 warnings); `tokens_export.py` gives the same `tokens.css` (only token descriptions changed); `check_spec.py` (pass). No string or component changed, so `copy_lint.py` was not run; the changed frame was not rendered or looked at; the in-game blur's frame time needs the in-game components (M6, M7).
- Checks run for M4.2a (2026-12-31): `contrast.py` on `color.fg.inverse` over the new primary hover color, 9.56:1 light, 11.06:1 dark, 13.75:1 high contrast dark, 12.67:1 high contrast light; `lint_ui.py` on the component sheet (0 errors, 0 warnings); `copy_lint.py` on all 250 strings (0 errors, 0 warnings); `tokens_export.py` regenerated `tokens.css` (34 lines added, none changed; the high-contrast and reduced-motion values in `tokens.a11y.css`); `check_spec.py` (pass); `cargo test -p codehud-theme` (11 unit, 22 generator). The window controls were drawn in light and dark on a Claude Design canvas, checked by reading its source only. Not run: a separate evaluator and headless Chrome renders.
- Checks run for M4.2b (2026-12-31): `contrast.py` on the scroll bar's `color.fg.subtle` over `color.surface.sunken` (non-text 3:1), 4.63:1 light, 8.11:1 dark, 16.00:1 high contrast dark, 10.87:1 high contrast light; `lint_ui.py` on the component sheet and the windows page (0 errors, 0 warnings each); `copy_lint.py` on all 252 strings (0 errors, 0 warnings); `tokens_export.py` regenerated `tokens.css` (4 lines added, none changed); the five caret-down files compared byte for byte with Phosphor core 2.0.8; `check_spec.py` (pass); `cargo test -p codehud-theme`. Not run: a separate evaluator and headless Chrome renders.
- Checks run for M4.2c (2027-01-01): the browser pane drew a `1px dashed` 40 px side as 8 dashes of 3 px with 2.3 px gaps, which `border.dash.*` pins; `tokens_export.py` regenerated `tokens.css` (2 lines added, none changed); `lint_ui.py` on the component sheet and the windows page (0 errors, 0 warnings each); `check_spec.py` (pass); `cargo test -p codehud-theme`. Not run: a separate evaluator and headless Chrome renders.
- Checks run for M4.3 (2027-01-01): `contrast.py` on 14 pairs, all pass: selected text 16.30:1 light, dark and HUD, 21.00:1 high contrast dark, 19.07:1 high contrast light (the canvas board says 21:1 there, wrongly: that theme keeps fg.inverse #f2f4f8); the selection fill 17.95:1 on the light surface, 14.75:1 on the light sunken box, 17.65:1 on the dark one and the HUD field, 17.25:1 high contrast light; the composition underline and the caret 17.65:1 on the HUD field; `composer.micDenied` 9.78:1 on the plate; the Voice banner's text 4.63:1 light, 9.64:1 dark. `copy_lint.py` on all 255 strings (0 errors, 0 warnings); `lint_ui.py` on the component sheet and the windows page (0 errors, 0 warnings, 434 s); `tokens_export.py` regenerated `tokens.css` (14 lines added, none changed); the Persian and Japanese samples compared byte for byte with the canvas boards, and the two new Voice screens' sidebars with the existing one; `check_spec.py` (pass); `cargo test -p codehud-theme` (11 unit, 22 generator). Not run: a separate evaluator and headless Chrome renders; the new sheet row and Voice screens were not looked at in a browser.
- Checks run for M4.4 (2027-01-01): `tokens_export.py` regenerated `tokens.css` (5 lines added, none changed); `lint_ui.py` on the component sheet and the windows page (0 errors, 0 warnings); `check_spec.py` (pass); `cargo test -p codehud-theme` (11 unit, 22 generator; the new tokens generate). No color or string changed, so `contrast.py` and `copy_lint.py` were not run. The six option boards were checked by reading their source. Not run: a separate evaluator and headless Chrome renders; the redrawn slider cells and the windows page's new lead paragraph were not looked at in a browser.
- Not run, carried into the build: keyboard and controller operation, screen-reader output, 200% text scaling and frame time with glass over games all need the running app; the spec pages are references, not the product.

## Handoff

- Format: handoff.code-first; audience: engineering and the coding sessions that build each milestone.
- What ships: `design/DESIGN.md`, `design/tokens/`, `design/designs/`, `design/content/strings.en.json`, `design/assets/app-icon/`, `design/assets/icons/`, `design/assets/fonts/`, `design/components/components.html`, `design/screens/`, `design/references/`, `design/_archive/` (with renders of every spec page in `previews/renders/`).
- Into the code: a build step turns `tokens.json`, the dark and high-contrast files and `design/designs/*.json` into generated Rust constants and shader values; nothing in the Rust code hardcodes a design value. Strings load from the strings file.
- Keeping design and code in sync: change the tokens or the decision first (say "change <decision>" to rerun the wizard stage), regenerate, then build; never edit generated constants or `tokens.css` by hand. The project CLAUDE.md tells every coding session to read this file first.
- Whether `design/` goes into git is decided when the repository is created.

## Change log

| Date | Change | Why | Decision IDs |
|---|---|---|---|
| 2026-12-11 | Spec locked from the wizard | Initial design | D001-D041 |
| 2026-12-11 | Dark tertiary text moved to #a0a8b5 | Failed 4.5:1 on glass over white (4.15:1) | D041 |
| 2026-12-11 | Glass saturation boost removed | Restraint pass | D041 |
| 2026-12-11 | Specs revised after the separate evaluator: Jelly orbit drops and bridge in the HUD screens, hold moved to Always allow, remap clash on the right row, real hooks format in the setup preview, neutral Listening and hold colors, 24px Undo, four corner sizes, distinct gallery previews, sample-data labels | Evaluator scored Philosophy, Hierarchy and Execution 3 of 5 | D041 |
| 2026-12-31 | M4.2a, window controls: the component sheet's literal values (aimed, pressed and thumb scales, the spinner's turn, the primary hover color, the controls' sizes) became tokens; the Select's open list under the field; a held D-pad or stick repeats after 400 ms, then every 120 ms; windows use Phosphor fill; four corner names, the unused sample removed | The kit (M4.2) needed values the sheet held only as CSS, and the Select, controller repeat and window icons were not designed | D088-D093 |
| 2026-12-31 | M4.2b, window controls: the Select's caret is Phosphor caret-down (added from v2.0.8); a thin scroll bar for the change preview box; Escape, the back button or a click outside cancels a remap; setup steps, banners and the preview take keyboard focus only; `settings.size.value` and `settings.controls.hold`; the remap sample reads ⌃⇧ Space | The kit's select, remap field and preview box needed what the sheet left to the browser or to text | D094-D099 |
| 2027-01-01 | M4.2c: the dashed outline as tokens (`border.dash.*`); the four "▾" D094 missed (written as an entity, in the game row's Corner select and on the windows page) drawn as the caret | The renderer draws the Needs a step chip's dashes, which the sheet left to the browser | D100-D101 |
| 2027-01-01 | M4.4, the window shell: the system's own title bar; both windows open 600 px tall (`size.window.height`), Setup fixed at 560 by 600, Settings resizable down to 720 by 340 (`size.window.settings-min-height`); Settings sections scroll beside the sidebar with the thin scroll bar; the HUD size setting runs 100% to 150% in steps of 10 (`scale.hud-size.*`), the sheet's and Settings' slider drawn at its start; the windows use Jelly orbit's type whatever the design and follow the system's theme and contrast, the High contrast setting staying the HUD's; the system's Reduce motion counts as at least Reduced | The Setup and Settings window shell (M4.4) needed a frame, a range and rules the design left open | D111-D118 |
| 2027-01-01 | M4.3, the text field and the composer: selected text as the inverse (`color.selection.*`); two underlines under composing text (`border.composition.*`); each typed line's direction from its first letter; a caret that blinks for 5 s after each key (`timing.caret-*`, `size.caret.*`); the composer grows to 5 lines (`size.composer.max-lines`), Shift+Return for a new line; the microphone not allowed, with 3 strings and the Voice screen's banner; a Composer text row on the sheet | The kit's text field and the composer (M4.3) needed states and values the design left open | D102-D110 |
| 2026-12-31 | M4.1, glass inside games: glass designs keep their glass in a game's frame, over a blur of the game that CodeHUD's in-game component draws under each plate through the renderer's mask; the tone recipe there only where the component cannot read the frame; S16 and the records that hung on D055 or D059 kept | Mehran: "the GLASSY PARTS should stay, but nobody asked for the square block!" | D078-D087 |
| 2026-12-30 | M4.1a, the renderer's inputs: reference x-height and floor as tokens and only Latin-type fallback faces scaled; reduced motion, motion off and reduced transparency as tokens; Jelly orbit's drop colors (the spec's where it shows them, the prototype's status drops), goo blend, nubs, shadow and one merged rim as `hud.jelly.*` in slots; Phosphor v2.0.8 icons and the eight M0.6 fonts in `design/assets/` | The renderer (M4.1a) needed values the spec held only as prose, hand-written CSS or prototype code | D072-D077 |
| 2026-12-30 | M3.2, the keyboard summon becomes Control+Shift+Space; 4 strings for the app bundle's microphone and Automation prompts and the tray icon's name | The macOS platform layer (M3.2) needed a summon chord that isn't macOS's input-source shortcut, and text the design left open | D069-D071 |
| 2026-12-29 | M2.4, stick thresholds: dead zone 0.30, outer ring at 0.90 with a fall-back at 0.80, release grace 60 ms, as tokens `stick.*` and `timing.release-grace` | The input model (M2.4) needed stick values the design left open | D067-D068 |
| 2026-12-29 | M2.2, the connection's states: the Connect step's states in the change box, Disconnect in place in Settings › Connection, removed lines and a scrolling full diff in the change preview box, the real hook entry in the specs, 18 strings | The hook installer (M2.2) needed states the design left open | D063-D066 |
| 2026-12-28 | M0.12, the in-game overlay: scope adds drawing inside games with opt-in, exclusions, anti-cheat protection and the backup, with per-game settings; Setup step 4, Games; backup answering with View; the settings ring knows the game in front; Games section, per-system steps, the anti-cheat dialog, backup order, in-game corner and size; game icons; eight components; 94 strings; backup-cue tokens; Linux udev rule and GNOME XWayland corner settled | The roadmap's design change after the in-game spikes M0.8 to M0.11 (Windows facts provisional until M0.9's royal-pc runs) | D042-D062 |
