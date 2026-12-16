# RajaLauncher · Launch desk

## 1. Foundations

A fast Windows launcher with one clear play action. The reference is the existing Fluent-inspired component set in src/components/ui.tsx. Retain familiar input semantics, Segoe text and native dialogs. The visual signature comes from a few flat, slanted timing marks and parallel lanes. The owner requested abstract graphical shapes with no turntable, glow, metallic effects or perspective. It is decoration, never a fabricated measurement. The desktop has one work area and one persistent navigator.

The old home duplicated player, core and runtime data, clipped the WASAPI label, and made every setting compete for attention. The new reading order is installation, selected core and launch, player and preset, then optional controls. A task opens where its controls fit.

## 2. Color

CSS variables in src/index.css are the source of truth. The paired values below list dark then light.

| Role | Dark | Light |
| --- | --- | --- |
| canvas / sidebar | #0b1019 / #101722 | #eff3f8 / #f8fafc |
| surface / subtle / hover | #141d2a / #101824 / #1c293b | #ffffff / #f4f7fb / #eaf1f8 |
| control / hover | #0f1724 / #192637 | #f9fbfe / #edf3fa |
| primary / secondary / tertiary | #edf4ff / #becbdd / #93a6be | #101f32 / #41536b / #526984 |
| border subtle / default / strong | #233144 / #304159 / #526884 | #dbe3ee / #c7d3e1 / #96a9c0 |
| action / hover / pressed | #58d9f6 / #88e7ff / #37bedf | #03668c / #065a7d / #124765 |
| action text / tint / line | #79e0fb / #163145 / #245775 | #05628a / #e2f4fa / #9bd8ec |
| success / warning / error text | #77e9bc / #ffd284 / #ffa2ac | #0c714e / #884600 / #b62039 |

The launch cover keeps a deep ink surface in both schemes. Flat artwork uses a slate blue field (#11253d), cobalt, cyan and periwinkle bars, and fine indigo tracks. Keep information out of non-text artwork. Never depend on hue alone to distinguish status.

## 3. Typography

Segoe UI Variable, Segoe UI, Microsoft YaHei UI, Yu Gothic UI, system sans. Technical values use Cascadia Code, Consolas or ui-monospace. Game title 26–42 px / 1.15, 650–700 weight. Page headings 22–24 px / 1.3, sections 15–16 px / 1.4. Actions and controls 13–15 px / 1.5, 500–600 weight. Captions 12 px, annotations and navigation group labels 11 px, compact instrument marks 10 px. Use tabular numerals, no forced letter spacing for long CJK labels.

## 4. Spacing and layout

2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 44, 48, 56 and 64 px. Thin rules are 1 px. The owner prefers sharper corners. Use 3 px for badges, 4 px for fields and buttons, 5 px for icons and the primary action, 6 px for row groups, and 8 px for large panels. Keep status dots and switches round. Recessed controls, subtle flat card outline, floating shadow reserved for dialogs. Default window 1180 × 760, desktop minimum 960 × 640. Sidebar 184–216 px, content max 1180 px. Group essential actions above secondary options. Compact layouts below desktop use a collapsible navigator, wrapping controls and stacked sections. On short windows secondary content scrolls, with no page-level sideways scrolling.

## 5. Components

- Navigation uses icon and label, selected background and edge indicator. Icon-only actions have translated names. Count indicators describe active items only.
- Primary action is a solid ice button on a dark cover. Secondary actions have quieter borders. Hover brightens and press moves by 1 px. Disabled actions cannot dispatch. Waiting, running and error states use text and icons. Stop is distinct from play.
- Context controls share one panel divided by vertical rules. Each opens a single task or navigates to an existing settings screen. Missing profiles and versions have a route to recovery.
- Sections group related rows. Switches use native button semantics, visible position and checked state. Selects retain keyboard access. Focus uses a 2 px ring. Inputs have clear labels. Warnings for command-line overrides remain visible.
- Dialogs use native modality, title, close action, Escape, constrained scrolling and focus restoration. Follow the [WAI dialog interaction pattern](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/examples/dialog/). Show loading, failure and empty states in the same context as the attempted action. Use a status region for save feedback and an alert for failures.

## 6. Motion

80 ms press, 140 ms hover, 180 ms entry. Use ease-out or cubic-bezier(.2,.7,.2,1). Only animate transform, filter and opacity. Honor reduced motion. No idle motion in the launcher while a game is running.

## 7. Verification and boundaries

Keep light and dark, zh/ja/en, all existing launch modes, profile selection, plugin tabs and per-instance settings. Use the existing browser preview fixtures for screenshots. Verify native callbacks without starting a real game. The installation page separates game and launcher updates in the same shell. First launch shows two actions, online installation and opening an existing folder. The launcher locks directory selection during checks and updates and validates the target before applying changes. Mobile widths are layout stress checks for this desktop app. Content dialogs and existing dense editors must remain reachable even at narrow widths. No user files or account information in screenshots.
