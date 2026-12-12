# Development governance workflow

This is the required workflow for every change to iMazing Craft: new features, fixes, interface changes and documentation-only changes. Read it before starting work. If this file is missing, recreate it first.

The owner publishes. Nothing is pushed to GitHub, released or uploaded unless the owner asks for it in that task.

---

## 1. Start: create a branch

1. Make sure the working tree is clean (`git status`). If it isn't, stop and ask the owner what to do with the uncommitted changes. Never discard them.
2. Update local `main` from `origin/main` if possible (`git fetch`, then fast-forward only).
3. Create a branch from `main` **before changing any file**:

   | Kind of work | Branch name |
   |---|---|
   | New feature | `feature/<short-name>` |
   | Bug fix | `fix/<short-name>` |
   | Documentation or process only | `docs/<short-name>` |
   | Release preparation | `release/<version>` |

4. Never commit directly on `main`. Merge into `main` only after Section 6 is complete and the owner has approved the merge.

## 2. Plan the work and choose the AI model

Write a short plan first: what changes, which existing features it touches, and how it will be tested.

Pick the model and reasoning level to match how complex the task is and how much is at stake. When unsure, go one level up. Never go below the level for that row.

| Task | Examples | Model | Reasoning level |
|---|---|---|---|
| Trivial | Fix a typo, change a label, small doc edits | Claude Haiku 5.5 | low |
| Routine | Add a translation, adjust spacing or colours, a small UI tweak in one screen | Claude Sonnet 5.5 | medium |
| Standard feature | A new dialog or filter, a change spanning a few modules, new tests | Claude Sonnet 5.5 or Claude Opus 5.5 | high |
| Complex or risky | USB/WPD device access, export and verification, backups and SQLite, Live Photo pairing, concurrency, performance, data-loss risk | Claude Opus 5.5 | high or max |
| Architecture or investigation | New subsystems (backup explorer, encryption), hard bugs reproduced only on hardware, security review | Claude Fable 5.2 or Claude Opus 5.5 | max |

Record the chosen model and level in the final report (Section 7).

## 3. Rules while building

### Keep the same look and feel
- Reuse the existing theme and widgets: the light and dark palettes in `src/preferences.rs`, the layout and components in `src/ui.rs` and the branding in `src/branding.rs`. Don't introduce new fonts, colour schemes or icon styles.
- Match existing patterns: sidebar navigation, centred modal cards with a dimmed backdrop, a close button and Escape, 30 px checkbox targets, 36 px close buttons, readable wrapped hint cards and a single page scrollbar.
- Every new screen must work in light and dark mode, in English and Arabic, with Arabic mirrored right to left, and at the compact window size.

### Don't break existing features or business workflows
These must keep working exactly as before unless the owner asks for a change:
- Device discovery, Trust/lock handling, multiple devices and disconnection.
- Read-only device access. **Nothing may change, delete or write to the iPhone or iPad** without a new, explicit confirmation step approved by the owner.
- Media browsing: albums, grid and list, previews, search, filters, sort, multi-select and Select All. Storage folders stay labelled separately from albums.
- Export selected / Export new items: original names and formats, never overwriting files, numbered names for collisions, retries, cancel, SHA-256 verification, and **Copied / Already copied / Skipped / Failed** with a reason and destination for each item. A partial file is never reported as complete.
- Live Photo pairs exported together, date folders, compatible copies (originals always kept), Compare with a PC folder, and Storage & media tools.
- Albums from an iPhone Shortcut list or an unencrypted backup. Backups are opened from a private temporary copy and never modified.
- Settings, export history, English/Arabic and light/dark preferences.
- The `--screenshot <file.png>` option, the setup and uninstall, and the portable package.
- Device data and backups stay on this PC. No uploads, accounts or telemetry.

Unfinished features stay out of the normal workflow. Sample data stays clearly labelled as sample data and never counts as a hardware result.

### Dependencies
Avoid new dependencies. If one is truly needed, record its version, licence and purpose in `docs/DEPENDENCIES.md`, make sure `scripts/notices.ps1` finds its licence text, and keep `Cargo.lock` frozen and committed.

## 4. Update the user guide in every language

Every feature or change to a workflow must update the user-facing text in **all languages the app ships: English and Arabic**.

- In-app guide: `src/guide.rs` (`SECTIONS`, each entry has an English and an Arabic title and body). Add or edit the section for the feature.
- Interface text: add every new English label to `src/translations.json` with its Arabic translation. No English-only labels.
- `README.md` and, when releasing, `docs/RELEASE-README.txt` and the release notes.
- If a new language is added later, it becomes part of this rule.

Check Arabic in the running app (in a screenshot) to confirm the shaping and right-to-left layout.

## 5. Test the feature, then the whole system

A feature is not complete until all of these pass:

1. **Feature tests:** add automated tests for the new behaviour, including failure and cancel paths.
2. **Full regression suite:** `build.cmd` (format check, all tests, optimised release build). Every test must pass. Hardware tests that are skipped must be listed as skipped, not as passed.
3. **Visual check:** run `stillport.exe --screenshot shots/<name>.png` for the new screens in English and Arabic, light and dark, and look at the pictures.
4. **Craft Anything check:** `rebuild_check` must pass (build and startup screenshot).
5. **Physical hardware (when the feature touches a device):** test on a real iPhone/iPad if one is connected. If not, mark it as **unverified on hardware**. Never claim hardware success from sample data or fixtures.
6. **Fix every bug found.** Re-run the full suite after each fix. Don't mark the feature complete while any test fails or a known bug is open. If a bug can't be fixed in this task, report it and ask the owner before continuing.

## 6. Finish

1. Commit on the branch with clear messages describing what changed and how it was tested. Commits use the owner's git identity. In PowerShell, write the message to a file and use `git commit -F <file>`.
2. Update `docs/VERIFICATION*.md` or `docs/PHYSICAL-TESTS.md` with the results when tests or hardware coverage changed.
3. Ask the owner before merging into `main`. After approval, merge with `--no-ff`. Don't push, tag a release or publish unless asked.

## 7. Final result report (always shared)

End every task with a report to the owner, in plain language:

- **What changed:** the feature or fix, and the branch name.
- **Model used:** the model and reasoning level, and why.
- **Look and feel:** confirmed consistent, with the screenshots checked.
- **Guide updated:** which sections, in English and Arabic.
- **Tests:** new tests added; full suite results (passed / failed / skipped); `rebuild_check` result.
- **Bugs found and fixed:** each one, and anything still open.
- **Hardware:** what passed on a real device, and what remains unverified.
- **Existing features:** confirmation that the workflows in Section 3 still work, or exactly what changed.
- **Next step:** what needs the owner's decision (merge, push, release).

---

## Checklist

- [ ] Clean tree, branch created from `main`
- [ ] Plan written, model and reasoning level chosen
- [ ] Same look and feel (light/dark, English/Arabic, compact size)
- [ ] No existing feature or workflow broken; device stays read-only
- [ ] Guide and interface text updated in English and Arabic
- [ ] Feature tests added; full suite passes; screenshots checked; `rebuild_check` passes
- [ ] All bugs found are fixed (or reported to the owner)
- [ ] Hardware status stated honestly
- [ ] Committed on the branch; merge only with owner approval; nothing published
- [ ] Final report shared
