# CodeHUD design spec

## Status

| Field | Value |
|---|---|
| State | Locked |
| Locked on | 2026-12-11 |
| Skill version | 1.0.0 |
| Produced by | wizard mode on Claude Code, with every option shown on a Claude Design canvas |
| Decision log | `design/_archive/decision-log.yaml` (41 records, 26 active) |
| Visual reference | The design canvas: https://claude.ai/artifact/QVq4H7kJqBG3TC7GP25v5K (every option board and the eight interactive prototypes; board sources copied to `design/_archive/previews/`) |

Load before designing or building anything in this project:

- Tokens: `design/tokens/tokens.json` (light windows), `design/tokens/tokens.dark.json` (dark windows and the HUD, always), `design/tokens/tokens.hc.json` and `tokens.hc.light.json` (high contrast), `design/tokens/tokens.css` (generated) and `design/tokens/tokens.a11y.css` (high contrast, reduced transparency and reduced motion, hand-written)
- Designs: `design/designs/*.json`, one per design; each overrides the shared tokens for type, corners, depth and icon weight
- Strings: `design/content/strings.en.json`, every interface string in the chosen voice
- App icon: `design/assets/app-icon/` (1024 default and dark, foreground layer, mono, small, unplated, tray templates)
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
| Keyboard summon is Ctrl+Option+Space | Placeholder since S6; remappable in Settings | No |
| The exact change Setup makes to Claude Code's settings | The preview box shows a placeholder hook entry | No: see Content needed |

## Decisions

Generated from the decision log; one row per active record. Superseded records stay in the archive.

| Stage | Decision | Value | Reason | Door | Decided by | Date |
|---|---|---|---|---|---|---|
| S0 | Intake | brief | Four contexts, three platforms, English, controller and keyboard | two-way | user | 2026-12-10 |
| S1 | Product framing | frame.answer-from-anywhere | The brief names one job and one audience | one-way | auto | 2026-12-11 |
| S2 | Platform and stack | stack.native-wgpu-renderer (fallback Bevy) | Lightest beside a running game; full shader control for the designs | one-way | user | 2026-12-11 |
| S3 | Accessibility | a11y.aa-plus | Unknown backgrounds, controller focus and heavy motion need focus appearance and motion off | one-way | user | 2026-12-11 |
| S4 | Scope | scope.balanced | Whole path to the first HUD answer in L0, plus interrupt and quiet mode | one-way | user | 2026-12-11 |
| S5 | Core flow | flow.hold-aim-release | The user's own gesture; face buttons stay with the game | two-way | user | 2026-12-11 |
| S5 | Free reply | Other item in every option set: voice first on a gamepad, typing on a keyboard | User request | two-way | user, kept after D012 (D027) | 2026-12-11 |
| S6 | Navigation | Chats-only ring; Settings on the top face button (X on Nintendo); Cmd or Ctrl comma | Keeps the ring for chats | one-way | user, kept after D012 (D028) | 2026-12-11 |
| S6 | Button glyphs | Follow the device in use: keyboard, Xbox, PlayStation, Nintendo | User request | two-way | user, kept after D012 (D029) | 2026-12-11 |
| S7 | Key screens, round 1 | at rest badge and ticker; answering card with context; result reading panel | Name the question, never approve blind, read without leaving the game | two-way | user, kept after D012 (D030) | 2026-12-11 |
| S7 | Key screens, round 2 | setup window; live reading panel for peeking; sidebar Settings window | Transparent first run, one reading panel, room for the gallery and remapping | two-way | user, kept after D012 (D031) | 2026-12-11 |
| S8 | Disclosure | disclosure.balanced | Every action one tilt away; slow path teaches the flick | two-way | user, kept after D012 (D032) | 2026-12-11 |
| S9 | Style direction | Eight designs: Jelly orbit (default, fan, firm wobble), Half pie, Hive, Orbits, Bezel, Radar lock, Tactical HUD, Console panel | The user took the radial family and kept the two panel designs | two-way | user | 2026-12-11 |
| S10 | Color | color.semantic-data, signal status | Color for status only, bright enough over any game | two-way | user | 2026-12-11 |
| S11 | Typography | type.per-design-kits, 16 OFL families | Each design keeps its type; trade-offs designed out | two-way | user | 2026-12-11 |
| S12 | Density | layout.calm, Comfortable with a Compact setting | Readable mid-game; one footprint across designs | two-way | user, kept after D012 (D033) | 2026-12-11 |
| S13 | Radius and depth | Per design: glass, tone and rings, soft shadows with or without bevel; glass by default | Depth follows each design | two-way | user, kept after D012 (D034) | 2026-12-11 |
| S14 | Icons | icons.phosphor, one weight per design | One licensed set, a voice per design | two-way | user | 2026-12-11 |
| S14 | Imagery | skipped | The HUD shows no photos or illustrations | two-way | auto (D038) | 2026-12-11 |
| S15 | Motion | motion.c-friendly, firm springs and per-design signature moves | The firm jelly as one spring for the HUD | two-way | user, kept after D012 (D035) | 2026-12-11 |
| S16 | Components | components.custom-kit-on-own-renderer | One kit keeps every design's look in the windows | one-way | user, kept after D012 (D036) | 2026-12-11 |
| S17 | Copy voice | voice.plain | Short full sentences that still say how to recover | two-way | user, kept after D012 (D037) | 2026-12-11 |
| S18 | Data visualization | skipped | No charts; counts and timers are text | two-way | auto (D039) | 2026-12-11 |
| S19 | Handoff | handoff.code-first | The repo is where the Rust build happens | two-way | user | 2026-12-11 |
| S20 | App icon | 20A jelly and drops: flat, two tones; hub, bridge and orange drop at 24 px and below; tray idle one circle, needs you hub, bridge and drop | Carries the default design and the needs-you state into the Dock and the tray | two-way | user | 2026-12-11 |
| S20 | Lock | locked | Checks run and passed; see Accessibility | n/a | user | 2026-12-11 |

"Kept after D012": D012 replaced D002 to add the two panel designs; the records that depended on D002 were re-recorded unchanged. Overrides the user waived by name: none.

## Foundations

Values live in `design/tokens/`; this section explains them. The HUD always renders with the dark values; the Setup and Settings windows follow the system.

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

High contrast (`tokens.hc.json`, `tokens.hc.light.json`): black plates, white text, 3px rims, no glass. All 71 semantic pairs measured with `contrast.py` pass WCAG AA (text 4.5:1, marks and outlines 3:1).

### Type, space, shape, motion

- Type: one kit per design, three roles (text, display, code); the default design uses Outfit and Sono. Roles `type.display`, `type.headline`, `type.title`, `type.body`, `type.label`, `type.caption`, `type.code`. Sizes are reference sizes at a 0.5 x-height (13, 15, 17, 20, 26, 32); the renderer scales each face by 0.5 divided by its measured x-height, with a 6.5px x-height floor. Identifiers always in the code font, ligatures off. One fallback chain: bundled Noto Sans for Latin, Greek, Cyrillic, Arabic, Hebrew, Devanagari and Thai, then the system's Chinese, Japanese and Korean fonts. Only the active design's fonts load.
- Space: ramp 0, 2, 4, 6, 8, 12, 16, 24, 32, 48, 64; semantic `space.inset|stack|inline|gap.*`. Density Comfortable (card padding 16, gap 8, answers 32, ring radius 180, slots 48) or Compact (12, 6, 28, 150, 40); couch scale 1.5 multiplies every HUD size.
- Radius and depth: per design (see `design/designs/`). Glass at 0.85 opacity with a 16px blur, never below 0.85, never glass on glass, upper layers solid; falls back to the 0.97 tone recipe without system blur, with reduce transparency, with high contrast or with the Solid panels setting. Nested corners: inner equals outer minus padding. Corner sizes in use in the default design and the windows: 4 (nested), 8, 20 and full. Focus: 2px ring, 2px offset, dark halo.
- Icons: Phosphor, currentColor, 24px grid; weight per design (Radar lock thin; Orbits, Bezel, Console panel regular; Hive, Tactical HUD bold; Jelly orbit fill; Half pie duotone). Sizes `icon.size.sm|md|lg|xl` (16, 20, 24, 32). Imagery: none in the HUD.
- Motion: one spring for position and scale (damping 0.75, stiffness 438.65, 382 ms, 2.84% overshoot) and one for color and opacity (damping 1, 279 ms); stagger 35 ms; aimed answer scale 1.3; per-design signature moves. Stick aiming animates, keyboard aiming is instant. Reduced motion: every move becomes a 160 ms fade. Motion off: no motion. Looping motion calms after 10 s and stops in quiet mode. Only transform and opacity animate.

## Components

Foundation: components.custom-kit-on-own-renderer, with AccessKit. Size ladder: Compact 28, default 32, couch 48. Field style: per design. Sheet: `design/components/components.html`.

| Component | Variants | Sizes | States built | Location |
|---|---|---|---|---|
| Hub | per design | slot size | default, aimed, focused, disabled (offline), working, error, done | components.html, HUD |
| Chat drop | needs, running, done | slot size | default, aimed, focused, working, error, done | components.html, HUD |
| Answer item | a drop with its number (the number key) or an icon (Later, Other, Open in terminal, Try again), label set outward from the hub | slot 40, 48, couch 72 | all nine | components.html, HUD |
| Question card | question, permission | card padding by density | default, focused, working, error, done | components.html, HUD |
| Ticker | needs, done, offline | label size | default, pointer over, focused, pressed, error, done | components.html, HUD |
| Toast with Undo | sent | label size | default, pointer over, focused, pressed, disabled (window passed), working, error, done | components.html, HUD |
| Other composer | voice, typing | card | all but pressed | components.html, HUD |
| Reading panel | result, live output | panel | default, focused, working, error, done | components.html, HUD |
| Hint bar | keyboard, Xbox, PlayStation, Nintendo | label size | default, disabled | components.html, HUD |
| Settings ring item | value cycling | 28, 32, couch | default, aimed, focused, pressed, disabled, done | components.html, HUD |
| Hold to confirm | always allow, interrupt, archive; progress shown as a ring on the aimed drop | 28, 32, couch | all nine | components.html, HUD |
| Button | primary, secondary | 32 | all nine | components.html, windows |
| Switch | on, off | 24 high | default, pointer over, aimed, focused, pressed, disabled, done | components.html, windows |
| Segmented control | density, motion | 28 segments | default, pointer over, aimed, focused, pressed, disabled, done | components.html, windows |
| Select | corner | 32 | default, pointer over, aimed, focused, pressed, done | components.html, windows |
| Size slider | HUD size | 24 target | default, pointer over, aimed, focused, pressed, disabled, done | components.html, windows |
| Design gallery tile | eight designs | 150 wide | all but disabled | components.html, windows |
| Button remap field | per action | 32 | default, pointer over, aimed, focused, pressed, working (waiting), error (clash), done | components.html, windows |
| Setup steps | three steps | label size | default, focused, working, error, done | components.html, windows |
| Change preview box | settings diff | fluid | default, focused, error, done | components.html, windows |
| Status banner | info, error, done | fluid | default, focused, working, error, done | components.html, windows |
| Sidebar item | seven sections | 32 | default, pointer over, aimed, focused, pressed, done (current) | components.html, windows |

States are the kit's nine (D036): default, pointer over, aimed, focused, pressed, disabled, working, error, done. Aimed is the strongest highlight; a disabled item explains why when aimed; every state is marked by shape or icon as well as color. States that do not apply to a component are noted on the sheet with the reason.

## Patterns

- Navigation (S6): a chats-only ring, oldest waiting first, eight in the fan and chats 9 to 16 on an outer ring by full tilt; inside a chat, its answers and Other (answer depth 2). Settings: the top face button while the HUD is open, a violet ring of Quiet mode, Design, Corner and size, Controls and Rumble, values changing in place; the Settings window for mouse users. The top button passes to the game while the HUD is closed.
- Flow (S5): hold the right-stick button, aim, release on a chat to open it, click the stick on an answer to send. One commit point; a centered release cancels or goes back; Always allow, Interrupt and Archive need a hold (Allow once sends on the click); every sent answer can be undone for 2 s. Keyboard: arrows or number keys, Return sends, Escape goes back, typing opens Other.
- Disclosure (S8): each state shows its own ring. Waiting: answers, Other, Later. Running: Peek, Interrupt, Open in terminal, Other. Done: Read result, Open in terminal, Archive, Other. Other is always last and Open in terminal always third. The ring draws after 250 ms; a faster flick acts without drawing it; sending still needs the stick click; a one-time tip teaches flicks.

### Key screens

| Screen | Layout module | Path | Notes |
|---|---|---|---|
| At rest | screen.rest-badge-ticker | `design/screens/hud.html` | no chats, a chat needs you, connection lost |
| Answering | screen.answer-card-with-context | `design/screens/hud.html` | question, permission prompt, sent with Undo, send failed; Comfortable, Compact, couch, high contrast over white |
| Reading a result | screen.result-reading-panel | `design/screens/hud.html` | result; loading and error on the component sheet |
| Peeking | screen.peek-live-reading-panel | `design/screens/hud.html` | live output with Jump to newest |
| First run | screen.setup-window | `design/screens/windows.html` | found, not found, change preview, applying, apply failed, waiting for the test answer, done; light and dark |
| Settings | screen.settings-sidebar | `design/screens/windows.html` | General, Design gallery, Controls with a clash, Voice without a microphone, Connection lost, Accessibility; light and dark |

The eight designs draw the HUD screens their own way; the canvas prototypes are the reference for each design's look.

### Scoped exceptions

| Where | What differs | Why | Logged as |
|---|---|---|---|
| Tactical HUD, Console panel | Not radial: rows and cards instead of a ring; same flow, Other item, glyphs and Settings button | The user kept the panel designs as selectable designs | D012 |
| Hive, Tactical HUD | Chamfered corners instead of round ones | Each design's shape language | D034 |
| Console panel | Dims the game behind a solid side panel (`color.bg.scrim`) | Its console-guide layout | D034 |
| Jelly orbit | Glossy, shaded drops and hub (a highlight gradient), against the anti-slop list's flat default | The jelly look the user chose from the prototype; the app icon stays flat because it sits beside flat system icons | D012 |

## Content

- Voice: voice.plain. Formality neutral, enthusiasm low, reading grade 7 or lower, sentence case, at most one exclamation mark and never in errors.
- Tone map: no humor in errors, permissions, interrupts or anything destructive.
- Glossary: preferred terms chat, answer, needs you, done, running; avoided terms session, task, submit; "Claude Code" only in setup, connection and empty states; "Claude" when it is the actor ("Hold to stop Claude").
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
- Lint: `copy_lint.py` on all 129 strings, 0 errors, 0 warnings.

### Content needed

| Placeholder | Where it appears | Owner | Status |
|---|---|---|---|
| The exact change Setup makes to Claude Code's settings (the preview shows a placeholder hook entry) | Setup, Connect step; change preview box | The milestone that builds the Claude Code connection | Open |
| App icon production files: layered Icon Composer file for macOS, ICO 16 to 256 with unplated forms, Linux PNG set, tray PNGs, all exported from the SVG sources in `design/assets/app-icon/` | App bundle, tray | Build milestone for packaging | Open |
| Sample project names, questions and output in specs (api-server, web-app, Redis) | All spec pages | Sample data only; never shipped | Labelled sample |

Licenses to carry: Phosphor Icons (MIT, keep the notice); all 16 interface fonts and the Noto fallback fonts (SIL Open Font License 1.1, keep the license text, do not sell the fonts alone, keep Reserved Font Names off modified versions).

## Data visualization

Skipped (D039): CodeHUD shows no charts; counts and timers are text. If usage history or session statistics are added, rerun S18.

## Accessibility

- Level: a11y.aa-plus; floor WCAG 2.2 AA plus 2.4.13 focus appearance and 2.3.3 motion off; APCA advisory.
- Targets: 24px minimum for the mouse in the tray and windows; HUD targets are stick-aimed and scale with density and couch size.
- Focus: 2px ring at 2px offset with a dark halo (`focus.ring.*`); the aimed state is the strongest highlight.
- High-contrast theme: yes (`tokens.hc.json`, `tokens.hc.light.json`, `tokens.a11y.css`); reduced motion: every move becomes a 160 ms fade; motion off: no motion; reduced transparency: glass becomes the solid tone recipe.
- Screen readers: AccessKit on every platform; every icon-only control has a name.
- Accepted exceptions: none.
- Checks run at lock: contrast on 71 semantic pairs (all pass); `lint_ui.py` on the component sheet and screens (0 errors, 0 warnings); `copy_lint.py` on 129 strings (0 errors, 0 warnings); renders of every page in headless Chrome; a separate evaluator over four rounds (final scores 4 of 5 on all six rubric axes, accepted); restraint pass (removed the glass saturation boost); `check_spec.py` (pass).
- Fixed during verification: dark tertiary text (4.15:1 on glass over white, now 5.05:1); the focus ring resolving to the light value inside dark sections (focus and icon aliases now repeat in every theme file).
- Not run, carried into the build: keyboard and controller operation, screen-reader output, 200% text scaling and frame time with glass over games all need the running app; the spec pages are references, not the product.

## Handoff

- Format: handoff.code-first; audience: engineering and the coding sessions that build each milestone.
- What ships: `design/DESIGN.md`, `design/tokens/`, `design/designs/`, `design/content/strings.en.json`, `design/assets/app-icon/`, `design/components/components.html`, `design/screens/`, `design/references/`, `design/_archive/` (with renders of every spec page in `previews/renders/`).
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
